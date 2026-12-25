use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use hp_domain::Clock;
use hp_domain::backup::CopyKind;
use rusqlite::Connection;
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::backup;
use crate::error::StoreError;
use crate::open::{database_path, open_database};
use crate::read_pool::ReadPool;
use crate::repo::agents::AgentsRepo;
use crate::repo::extensions::ExtensionsRepo;
use crate::repo::identities::IdentitiesRepo;
use crate::repo::labels::{GroupsRepo, StagesRepo};
use crate::repo::presets::PresetsRepo;
use crate::repo::profiles::ProfilesRepo;
use crate::repo::routes::RoutesRepo;
use crate::repo::seals::{Keyring, SealsRepo};
use crate::repo::settings::SettingsRepo;
use crate::repo::subscriptions::SubscriptionsRepo;
use crate::repo::transfer::TransferRepo;
use crate::writer::{Change, Msg, WriterStats, erase, run_writer};

const QUEUE_CAPACITY: usize = 1024;
const EVENT_CAPACITY: usize = 1024;
/// A write-free stretch this long ends with a passive WAL checkpoint (08 §2.2).
const IDLE_CHECKPOINT: Duration = Duration::from_secs(30);

/// Sent after COMMIT. A subscriber that lags re-reads the whole list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreEvent {
    Changed {
        table: &'static str,
        ids: Vec<String>,
    },
}

struct Inner {
    queue: mpsc::Sender<Msg>,
    readers: Arc<ReadPool>,
    events: broadcast::Sender<StoreEvent>,
    clock: Arc<dyn Clock>,
    #[cfg(any(test, feature = "test-support"))]
    stats: Arc<WriterStats>,
    writer: Mutex<Option<JoinHandle<()>>>,
    keys: Keyring,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

impl Store {
    pub async fn open(data_root: &Path, clock: Arc<dyn Clock>) -> Result<Self, StoreError> {
        let root = data_root.to_path_buf();
        let open_clock = Arc::clone(&clock);
        let (conn, readers) = tokio::task::spawn_blocking(move || {
            let conn = open_database(&root, open_clock.as_ref())?;
            let readers = ReadPool::open(&database_path(&root))?;
            Ok::<_, StoreError>((conn, readers))
        })
        .await
        .map_err(|e| StoreError::Task(e.to_string()))??;

        let (queue, receiver) = mpsc::channel(QUEUE_CAPACITY);
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let writer_events = events.clone();
        let stats = Arc::new(WriterStats::default());
        let writer_stats = Arc::clone(&stats);
        let idle_queue = queue.downgrade();
        let idle_stats = Arc::clone(&stats);
        let writer = std::thread::Builder::new()
            .name("hp-store-writer".to_owned())
            .spawn(move || run_writer(conn, receiver, &writer_events, &writer_stats))
            .map_err(StoreError::WriterThread)?;
        tokio::spawn(idle_checkpoints(idle_queue, idle_stats, IDLE_CHECKPOINT));
        Ok(Self {
            inner: Arc::new(Inner {
                queue,
                readers,
                events,
                clock,
                #[cfg(any(test, feature = "test-support"))]
                stats,
                writer: Mutex::new(Some(writer)),
                keys: Keyring::default(),
            }),
        })
    }

    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<StoreEvent> {
        self.inner.events.subscribe()
    }

    #[must_use]
    pub fn settings(&self) -> SettingsRepo {
        SettingsRepo::new(self.clone())
    }

    #[must_use]
    pub fn identities(&self) -> IdentitiesRepo {
        IdentitiesRepo::new(self.clone())
    }

    #[must_use]
    pub fn presets(&self) -> PresetsRepo {
        PresetsRepo::new(self.clone())
    }

    #[must_use]
    pub fn profiles(&self) -> ProfilesRepo {
        ProfilesRepo::new(self.clone())
    }

    #[must_use]
    pub fn seals(&self) -> SealsRepo {
        SealsRepo::new(self.clone())
    }

    /// The keys of the profiles whose password has been given.
    pub(crate) fn keys(&self) -> &Keyring {
        &self.inner.keys
    }

    #[must_use]
    pub fn agents(&self) -> AgentsRepo {
        AgentsRepo::new(self.clone())
    }

    #[must_use]
    pub fn routes(&self) -> RoutesRepo {
        RoutesRepo::new(self.clone())
    }

    #[must_use]
    pub fn extensions(&self) -> ExtensionsRepo {
        ExtensionsRepo::new(self.clone())
    }

    #[must_use]
    pub fn subscriptions(&self) -> SubscriptionsRepo {
        SubscriptionsRepo::new(self.clone())
    }

    #[must_use]
    pub fn transfer(&self) -> TransferRepo {
        TransferRepo::new(self.clone())
    }

    /// Writes a copy of the database into the folder `data_root`.
    pub async fn back_up(&self, data_root: &Path, kind: CopyKind) -> Result<(), StoreError> {
        let (root, clock) = (data_root.to_path_buf(), Arc::clone(&self.inner.clock));
        self.read(move |conn| backup::make(conn, &root, kind, &*clock))
            .await
    }

    #[must_use]
    pub fn groups(&self) -> GroupsRepo {
        GroupsRepo::new(self.clone())
    }

    #[must_use]
    pub fn stages(&self) -> StagesRepo {
        StagesRepo::new(self.clone())
    }

    /// Closes the readers, finishes the queued writes, checkpoints the WAL and closes the
    /// writer connection. The readers go first so that the writer is the last connection and
    /// SQLite removes `-wal` and `-shm` with it. Clones of the store get `WriterGone` on writes
    /// and `Closed` on reads afterwards.
    pub async fn close(self) -> Result<(), StoreError> {
        self.inner.readers.close().await;
        let (ack, answer) = oneshot::channel();
        let result = if self.inner.queue.send(Msg::Shutdown(ack)).await.is_ok() {
            answer.await.unwrap_or(Err(StoreError::WriterGone))
        } else {
            // Closed through another clone already.
            Ok(())
        };
        let handle = self
            .inner
            .writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(handle) = handle {
            tokio::task::spawn_blocking(move || handle.join())
                .await
                .map_err(|e| StoreError::Task(e.to_string()))?
                .map_err(|_| StoreError::WriterGone)?;
        }
        result
    }

    pub(crate) fn now_ms(&self) -> i64 {
        self.inner.clock.now_ms()
    }

    /// Empties the journal: what a page held before its last change is still in there.
    pub(crate) async fn wipe_journal(&self) -> Result<(), StoreError> {
        let wiped = self.inner.queue.send(Msg::Wipe).await;
        wiped.map_err(|_| StoreError::WriterGone)
    }

    /// A single job: grouped with its neighbours into one transaction.
    pub(crate) async fn write<T, F>(&self, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<(T, Vec<Change>), StoreError> + Send + 'static,
    {
        let (job, answer) = erase(f);
        self.submit(Msg::Single(job), answer).await
    }

    /// A bulk job: its own transaction, all or nothing (08 §2.8).
    pub(crate) async fn write_bulk<T, F>(&self, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<(T, Vec<Change>), StoreError> + Send + 'static,
    {
        let (job, answer) = erase(f);
        self.submit(Msg::Bulk(job), answer).await
    }

    async fn submit<T>(
        &self,
        msg: Msg,
        answer: oneshot::Receiver<Result<T, StoreError>>,
    ) -> Result<T, StoreError> {
        self.inner
            .queue
            .send(msg)
            .await
            .map_err(|_| StoreError::WriterGone)?;
        // The reply sender is dropped unanswered when the writer stops with the job queued.
        answer.await.map_err(|_| StoreError::WriterGone)?
    }

    pub(crate) async fn read<T, F>(&self, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
    {
        self.inner.readers.with(f).await
    }

    /// Runs a statement as a single job.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn write_raw_for_test(&self, sql: &'static str) -> Result<(), StoreError> {
        self.write(move |conn| {
            conn.execute_batch(sql)?;
            Ok(((), Vec::new()))
        })
        .await
    }

    /// Parks the writer thread inside a job until [`WriterHold::release`], so that the jobs
    /// queued meanwhile are certain to form one group.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn hold_writer_for_test(&self) -> WriterHold {
        let (release, parked) = std::sync::mpsc::channel::<()>();
        let (started, running) = oneshot::channel();
        let store = self.clone();
        let task = tokio::spawn(async move {
            store
                .write(move |_| {
                    let _ = started.send(());
                    // Ends when the sender is dropped.
                    let _ = parked.recv();
                    Ok(((), Vec::new()))
                })
                .await
        });
        let _ = running.await;
        WriterHold { release, task }
    }

    /// How many passive checkpoints the idle timer has made the writer run.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn idle_checkpoints_for_test(&self) -> u64 {
        self.inner
            .stats
            .checkpoints
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// How many messages wait for the writer.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn queued_for_test(&self) -> usize {
        self.inner.queue.max_capacity() - self.inner.queue.capacity()
    }

    /// Runs `SELECT COUNT(*) ...` on a reader.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn count_for_test(&self, sql: &'static str) -> Result<i64, StoreError> {
        self.read(move |conn| Ok(conn.query_row(sql, [], |r| r.get(0))?))
            .await
    }
}

/// Asks the writer for a passive checkpoint after every stretch of `every` without commits. Ends
/// with the store: the queue is only held weakly.
async fn idle_checkpoints(queue: mpsc::WeakSender<Msg>, stats: Arc<WriterStats>, every: Duration) {
    let mut seen = stats.commits.load(std::sync::atomic::Ordering::Acquire);
    loop {
        tokio::time::sleep(every).await;
        let Some(queue) = queue.upgrade() else {
            return;
        };
        let now = stats.commits.load(std::sync::atomic::Ordering::Acquire);
        if now == seen && queue.try_send(Msg::Checkpoint).is_err() && queue.is_closed() {
            return;
        }
        seen = now;
    }
}

/// See [`Store::hold_writer_for_test`].
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
pub struct WriterHold {
    release: std::sync::mpsc::Sender<()>,
    task: tokio::task::JoinHandle<Result<(), StoreError>>,
}

#[cfg(any(test, feature = "test-support"))]
impl WriterHold {
    pub async fn release(self) {
        drop(self.release);
        let _ = self.task.await;
    }
}

#[cfg(test)]
mod tests {
    use hp_domain::SystemClock;

    use super::*;

    #[tokio::test]
    async fn bulk_job_runs_alone_and_rolls_back_whole() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), Arc::new(SystemClock))
            .await
            .unwrap();
        let failed = store
            .write_bulk(|conn| {
                conn.execute_batch("INSERT INTO setting VALUES ('x', '1', 0)")?;
                conn.execute_batch("INSERT INTO setting VALUES ('y', 'not json', 0)")?;
                Ok(((), Vec::new()))
            })
            .await;
        assert!(failed.is_err());
        // The first statement sits in the same savepoint, so it is gone with the failure.
        assert_eq!(
            store
                .count_for_test("SELECT COUNT(*) FROM setting")
                .await
                .unwrap(),
            0
        );
        store
            .write_bulk(|conn| {
                conn.execute_batch("INSERT INTO setting VALUES ('z', '1', 0)")?;
                Ok(((), Vec::new()))
            })
            .await
            .unwrap();
        assert_eq!(
            store
                .count_for_test("SELECT COUNT(*) FROM setting")
                .await
                .unwrap(),
            1
        );
        store.close().await.unwrap();
    }
}
