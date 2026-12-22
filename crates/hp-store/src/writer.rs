//! The writer thread: group commit of single jobs, bulk jobs one by one (08 §2.7).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use rusqlite::{Connection, TransactionBehavior};
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::error::StoreError;
use crate::store::StoreEvent;

const GROUP_LIMIT: usize = 64;

/// Rows a job touched, reported to subscribers after COMMIT.
#[derive(Debug)]
pub(crate) struct Change {
    pub table: &'static str,
    pub ids: Vec<String>,
}

pub(crate) enum Step<'a> {
    Run(&'a Connection),
    /// The job will not run; tell its caller why.
    Abort(StoreError),
}

pub(crate) struct Done {
    changes: Vec<Change>,
    /// `None` after a successful commit, the failure otherwise.
    deliver: Box<dyn FnOnce(Option<StoreError>) + Send>,
}

pub(crate) type Job = Box<dyn for<'a> FnOnce(Step<'a>) -> Option<Done> + Send>;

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
    /// The same to the end, and the file of the journal becomes empty.
    Wipe,
    Shutdown(oneshot::Sender<Result<(), StoreError>>),
}

/// Wraps a typed job; the receiver yields its result once the transaction is committed.
pub(crate) fn erase<T, F>(f: F) -> (Job, oneshot::Receiver<Result<T, StoreError>>)
where
    T: Send + 'static,
    F: FnOnce(&Connection) -> Result<(T, Vec<Change>), StoreError> + Send + 'static,
{
    let (reply, receiver) = oneshot::channel();
    let job: Job = Box::new(move |step| match step {
        Step::Run(conn) => match f(conn) {
            Ok((value, changes)) => Some(Done {
                changes,
                deliver: Box::new(move |failure| {
                    let _ = reply.send(failure.map_or(Ok(value), Err));
                }),
            }),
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
    events: &broadcast::Sender<StoreEvent>,
    stats: &WriterStats,
) {
    let mut carried: Option<Msg> = None;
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
            Msg::Wipe => {
                if let Err(e) = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())) {
                    tracing::warn!(error = %e, "the journal keeps what it has");
                }
            }
            Msg::Bulk(job) => commit_group(&mut conn, vec![job], events, stats),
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
                commit_group(&mut conn, group, events, stats);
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

fn finish(conn: Connection) -> Result<(), StoreError> {
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    conn.close().map_err(|(_, e)| StoreError::Sqlite(e))
}

fn commit_failure(e: &rusqlite::Error) -> StoreError {
    StoreError::CommitFailed {
        code: e.sqlite_error_code(),
        message: e.to_string(),
    }
}

fn commit_group(
    conn: &mut Connection,
    jobs: Vec<Job>,
    events: &broadcast::Sender<StoreEvent>,
    stats: &WriterStats,
) {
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
        match tx.savepoint() {
            Ok(sp) => {
                // A job that fails leaves `sp` to roll back on drop; its neighbours stay.
                if let Some(finished) = job(Step::Run(&sp)) {
                    match sp.commit() {
                        Ok(()) => done.push(finished),
                        Err(e) => (finished.deliver)(Some(StoreError::Sqlite(e))),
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
            for finished in done {
                for change in finished.changes {
                    // No subscribers is normal.
                    let _ = events.send(StoreEvent::Changed {
                        table: change.table,
                        ids: change.ids,
                    });
                }
                (finished.deliver)(None);
            }
        }
        Err(e) => {
            for finished in done {
                (finished.deliver)(Some(commit_failure(&e)));
            }
        }
    }
}
