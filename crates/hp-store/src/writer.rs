//! The writer thread: group commit of single jobs, bulk jobs one by one (08 §2.7).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use rusqlite::{Connection, TransactionBehavior};
use tokio::sync::{mpsc, oneshot};

use crate::error::StoreError;

const GROUP_LIMIT: usize = 64;

pub(crate) enum Step<'a> {
    Run(&'a Connection),
    /// The job will not run; tell its caller why.
    Abort(StoreError),
}

/// Tells the caller how the transaction has ended: `None` after a successful commit, the failure
/// otherwise.
type Deliver = Box<dyn FnOnce(Option<StoreError>) + Send>;

/// `None`: the job has failed, and its caller knows.
pub(crate) type Job = Box<dyn for<'a> FnOnce(Step<'a>) -> Option<Deliver> + Send>;

/// What the writer tells the idle-checkpoint timer (and the tests) about itself.
#[derive(Debug, Default)]
pub(crate) struct WriterStats {
    /// Committed transactions.
    pub commits: AtomicU64,
    /// Something was committed since the last checkpoint.
    pub dirty: AtomicBool,
    pub checkpoints: AtomicU64,
}

pub(crate) enum Msg {
    Single(Job),
    Bulk(Job),
    /// `PRAGMA wal_checkpoint(PASSIVE)` if anything was written since the last one (08 §2.2).
    Checkpoint,
    /// The same to the end, and the file of the journal becomes empty. While somebody reads the
    /// database that does not work, and the next [`Msg::Checkpoint`] tries again.
    Wipe,
    Shutdown(oneshot::Sender<Result<(), StoreError>>),
}

/// Wraps a typed job; the receiver yields its result once the transaction is committed.
pub(crate) fn erase<T, F>(f: F) -> (Job, oneshot::Receiver<Result<T, StoreError>>)
where
    T: Send + 'static,
    F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
{
    let (reply, receiver) = oneshot::channel();
    let job: Job = Box::new(move |step| match step {
        Step::Run(conn) => match f(conn) {
            Ok(value) => Some(Box::new(move |failure| {
                let _ = reply.send(failure.map_or(Ok(value), Err));
            })),
            Err(e) => {
                let _ = reply.send(Err(e));
                None
            }
        },
        Step::Abort(e) => {
            let _ = reply.send(Err(e));
            None
        }
    });
    (job, receiver)
}

pub(crate) fn run_writer(
    mut conn: Connection,
    mut queue: mpsc::Receiver<Msg>,
    stats: &WriterStats,
) {
    let mut carried: Option<Msg> = None;
    let mut is_wipe_due = false;
    let shutdown = loop {
        let msg = match carried.take() {
            Some(msg) => msg,
            None => match queue.blocking_recv() {
                Some(msg) => msg,
                None => break None,
            },
        };
        match msg {
            Msg::Shutdown(ack) => break Some(ack),
            Msg::Wipe => is_wipe_due = !wipe(&conn),
            Msg::Checkpoint if is_wipe_due => is_wipe_due = !wipe(&conn),
            Msg::Checkpoint => {
                if stats.dirty.swap(false, Ordering::AcqRel) {
                    match conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(())) {
                        Ok(()) => {
                            stats.checkpoints.fetch_add(1, Ordering::AcqRel);
                        }
                        Err(e) => tracing::warn!(error = %e, "idle WAL checkpoint failed"),
                    }
                }
            }
            Msg::Bulk(job) => commit_group(&mut conn, vec![job], stats),
            Msg::Single(first) => {
                let mut group = vec![first];
                while group.len() < GROUP_LIMIT {
                    match queue.try_recv() {
                        Ok(Msg::Single(job)) => group.push(job),
                        Ok(other) => {
                            carried = Some(other);
                            break;
                        }
                        Err(_) => break,
                    }
                }
                commit_group(&mut conn, group, stats);
            }
        }
    };
    let result = finish(conn);
    match shutdown {
        Some(ack) => {
            let _ = ack.send(result);
        }
        None => {
            if let Err(e) = result {
                tracing::warn!(error = %e, "store writer failed to close the database");
            }
        }
    }
}

/// Empties the file of the journal. `false`: somebody still reads what is in it.
fn truncate(conn: &Connection) -> Result<bool, rusqlite::Error> {
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
        let is_busy: bool = row.get(0)?;
        Ok(!is_busy)
    })
}

/// Whether it is done.
fn wipe(conn: &Connection) -> bool {
    match truncate(conn) {
        Ok(true) => return true,
        Ok(false) => tracing::info!("somebody reads the journal, so it is emptied later"),
        Err(e) => tracing::warn!(error = %e, "the journal keeps what it has"),
    }
    false
}

fn finish(conn: Connection) -> Result<(), StoreError> {
    if !truncate(&conn)? {
        tracing::warn!("somebody else reads the database, so its journal stays");
    }
    conn.close().map_err(|(_, e)| StoreError::Sqlite(e))
}

fn commit_failure(e: &rusqlite::Error) -> StoreError {
    StoreError::CommitFailed {
        code: e.sqlite_error_code(),
        message: e.to_string(),
    }
}

fn commit_group(conn: &mut Connection, jobs: Vec<Job>, stats: &WriterStats) {
    let mut tx = match conn.transaction_with_behavior(TransactionBehavior::Immediate) {
        Ok(tx) => tx,
        Err(e) => {
            for job in jobs {
                job(Step::Abort(commit_failure(&e)));
            }
            return;
        }
    };
    let mut done = Vec::with_capacity(jobs.len());
    for job in jobs {
        // A full disk makes SQLite take back all of it in the middle. Whatever came after that
        // would be written on its own, and its caller would hear that it has failed.
        if tx.is_autocommit() {
            job(Step::Abort(StoreError::CommitFailed {
                code: None,
                message: "the transaction was taken back".to_owned(),
            }));
            continue;
        }
        match tx.savepoint() {
            Ok(sp) => {
                // A job that fails leaves `sp` to roll back on drop; its neighbours stay.
                if let Some(deliver) = job(Step::Run(&sp)) {
                    match sp.commit() {
                        Ok(()) => done.push(deliver),
                        Err(e) => deliver(Some(StoreError::Sqlite(e))),
                    }
                }
            }
            Err(e) => {
                job(Step::Abort(StoreError::Sqlite(e)));
            }
        }
    }
    match tx.commit() {
        Ok(()) => {
            stats.commits.fetch_add(1, Ordering::AcqRel);
            stats.dirty.store(true, Ordering::Release);
            for deliver in done {
                deliver(None);
            }
        }
        Err(e) => {
            for deliver in done {
                deliver(Some(commit_failure(&e)));
            }
        }
    }
}
