use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

use hp_domain::Clock;
use hp_domain::backup::CopyKind;
use rusqlite::Connection;
use tokio::sync::{mpsc, oneshot};

use crate::backup;
use crate::error::StoreError;
use crate::open::{Opened, database_path, open};
use crate::read_pool::ReadPool;
use crate::repo::agents::AgentsRepo;
use crate::repo::extensions::ExtensionsRepo;
use crate::repo::identities::IdentitiesRepo;
use crate::repo::labels::{GroupsRepo, StagesRepo};
use crate::repo::presets::PresetsRepo;
use crate::repo::profiles::{self, ProfilesRepo};
use crate::repo::routes::RoutesRepo;
use crate::repo::seals::{Keyring, SealsRepo};
use crate::repo::settings::SettingsRepo;
use crate::repo::subscriptions::SubscriptionsRepo;
use crate::repo::transfer::TransferRepo;
use crate::writer::{Msg, WriterStats, erase, run_writer};

const QUEUE_CAPACITY: usize = 1024;
/// A write-free stretch this long ends with a passive WAL checkpoint (08 §2.2).
const IDLE_CHECKPOINT: Duration = Duration::from_secs(30);
/// How long another program may hold an older copy before it is tried again.
const HIDES_AGAIN_IN: Duration = Duration::from_mins(5);

struct Inner {
    root: PathBuf,
    queue: mpsc::Sender<Msg>,
    readers: Arc<ReadPool>,
    clock: Arc<dyn Clock>,
    #[cfg(any(test, feature = "test-support"))]
    stats: Arc<WriterStats>,
    writer: Mutex<Option<JoinHandle<()>>>,
    keys: Keyring,
    /// Asks for [`hide_in_copies`].
    to_hide: mpsc::Sender<()>,
    /// Whoever works with the older copies does it alone: one that is just being made knows nothing
    /// of the password a profile gets meanwhile.
    copies: Arc<Mutex<()>>,
    is_as_before: bool,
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
        let (opened, readers) = tokio::task::spawn_blocking(move || {
            let opened = open(&root, open_clock.as_ref())?;
            let readers = ReadPool::open(&database_path(&root))?;
            Ok::<_, StoreError>((opened, readers))
        })
        .await
        .map_err(|e| StoreError::Task(e.to_string()))??;
        let Opened { conn, is_as_before } = opened;

        let (queue, receiver) = mpsc::channel(QUEUE_CAPACITY);
        let stats = Arc::new(WriterStats::default());
        let writer_stats = Arc::clone(&stats);
        let idle_queue = queue.downgrade();
        let idle_stats = Arc::clone(&stats);
        let writer = std::thread::Builder::new()
            .name("hp-store-writer".to_owned())
            .spawn(move || run_writer(conn, receiver, &writer_stats))
            .map_err(StoreError::WriterThread)?;
        tokio::spawn(idle_checkpoints(idle_queue, idle_stats, IDLE_CHECKPOINT));
        let (to_hide, asked) = mpsc::channel(1);
        let store = Self {
            inner: Arc::new(Inner {
                root: data_root.to_path_buf(),
                queue,
                readers,
                clock,
                #[cfg(any(test, feature = "test-support"))]
                stats,
                writer: Mutex::new(Some(writer)),
                keys: Keyring::default(),
                to_hide,
                copies: Arc::default(),
                is_as_before,
            }),
        };
        tokio::spawn(hide_in_copies(asked, Arc::downgrade(&store.inner)));
        // The last run may not have got that far.
        store.hide_in_copies();
        Ok(store)
    }

    /// Whether the copy the person has wanted in the place of the database has not got there.
    #[must_use]
    pub fn is_as_before(&self) -> bool {
        self.inner.is_as_before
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
        self.with_copies(move |conn| backup::make(conn, &root, kind, &*clock))
            .await
    }

    /// The folder of all the data.
    pub(crate) fn root(&self) -> PathBuf {
        self.inner.root.clone()
    }

    pub(crate) async fn with_copies<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        let copies = Arc::clone(&self.inner.copies);
        self.read(move |conn| {
            let _alone = copies.lock().unwrap_or_else(PoisonError::into_inner);
            work(conn)
        })
        .await
    }

    /// Before long the older copies tell no more of the profiles with a password, and of those that
    /// were deleted for good, than the database does.
    pub(crate) fn hide_in_copies(&self) {
        // It is asked for already, or the store is closed.
        let _ = self.inner.to_hide.try_send(());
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
        F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
    {
        let (job, answer) = erase(f);
        self.submit(Msg::Single(job), answer).await
    }

    /// A bulk job: its own transaction, all or nothing (08 §2.8).
    pub(crate) async fn write_bulk<T, F>(&self, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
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
            Ok(())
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
                    Ok(())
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

/// See [`Store::hide_in_copies`]. Ends with the store.
async fn hide_in_copies(mut asked: mpsc::Receiver<()>, store: Weak<Inner>) {
    while asked.recv().await.is_some() {
        while let Some(inner) = store.upgrade() {
            let store = Store { inner };
            let root = store.root();
            let hidden = store.with_copies(move |conn| backup::hide(conn, &root));
            let done = match hidden.await {
                Ok(deleted) if deleted.is_empty() => Ok(()),
                Ok(deleted) => {
                    let forget = move |conn: &Connection| profiles::forget_deleted(conn, &deleted);
                    store.write(forget).await
                }
                Err(error) => Err(error),
            };
            if matches!(
                done,
                Ok(()) | Err(StoreError::Closed | StoreError::WriterGone)
            ) {
                break;
            }
            // The store may be closed meanwhile.
            drop(store);
            tokio::time::sleep(HIDES_AGAIN_IN).await;
        }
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
                Ok(())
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
                Ok(())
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
