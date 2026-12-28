//! Long operations (01 §4.4): how far each of them is, and how it has ended.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use hp_domain::Clock;
use hp_domain::command::system::{OperationInfo, OperationState};
use hp_domain::command::{Caller, OperationOutcome};
use hp_domain::event::{CoreEvent, OperationProgress};
use hp_domain::id::OperationId;
use hp_platform::sync::lock;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};
use tokio_util::sync::CancellationToken;

use crate::events::Events;

/// A finished result is kept this long.
const RESULT_TTL: Duration = Duration::from_secs(600);
/// At most 10 progress events per second and operation.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
/// At the end of the program an operation has this long to take back what it has half done.
const ENDS_IN: Duration = Duration::from_secs(30);

/// Why `wait` returned without an outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitError {
    /// The id is not in the registry: never existed, or its result expired.
    Unknown,
    Timeout,
}

#[derive(Debug)]
struct Entry {
    info: watch::Sender<OperationInfo>,
    stop: CancellationToken,
    finished_at: Option<Instant>,
}

type Entries = HashMap<OperationId, Entry>;

/// A cheap handle; clones share one state.
#[derive(Clone)]
pub struct OperationRegistry {
    entries: Arc<Mutex<Entries>>,
    events: Events,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for OperationRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OperationRegistry").finish_non_exhaustive()
    }
}

/// Tells how far the operation is. What comes too often is left out, but never the last of it.
async fn follow(mut info: watch::Receiver<OperationInfo>, events: Events) {
    while info.changed().await.is_ok() {
        let (progress, state) = {
            let info = info.borrow_and_update();
            (info.progress, info.state)
        };
        if let Some(progress) = progress {
            events.tell(CoreEvent::Operation(progress));
        }
        if state == OperationState::Finished {
            return;
        }
        sleep(PROGRESS_INTERVAL).await;
    }
}

impl OperationRegistry {
    pub(crate) fn new(events: Events, clock: Arc<dyn Clock>) -> Self {
        Self {
            entries: Arc::default(),
            events,
            clock,
        }
    }

    /// Those that are still known.
    fn entries(&self) -> MutexGuard<'_, Entries> {
        let mut entries = lock(&self.entries);
        entries.retain(|_, it| it.finished_at.is_none_or(|at| at.elapsed() < RESULT_TTL));
        entries
    }

    /// Registers a running operation of the command `command`. The token is cancelled by
    /// `operation_cancel`; the operation's task decides how fast it stops and then calls `finish`.
    /// Needs a tokio runtime.
    pub fn start(&self, command: &str, caller: &Caller) -> (OperationId, CancellationToken) {
        let (op_id, stop) = (OperationId::new(), CancellationToken::new());
        let (info, news) = watch::channel(OperationInfo {
            op_id,
            command: command.to_owned(),
            started_at_ms: self.clock.now_ms(),
            state: OperationState::Running,
            progress: None,
            outcome: None,
        });
        tokio::spawn(follow(news, self.events.clone()));
        let entry = Entry {
            info,
            stop: stop.clone(),
            finished_at: None,
        };
        self.entries().insert(op_id, entry);
        tracing::debug!(%op_id, ?caller, "operation registered");
        (op_id, stop)
    }

    pub fn progress(&self, progress: OperationProgress) {
        self.change(progress.op_id, |entry| {
            let tell = |info: &mut OperationInfo| info.progress = Some(progress);
            entry.info.send_modify(tell);
        });
    }

    /// Records the outcome; the first call wins.
    pub fn finish(&self, op: OperationId, outcome: OperationOutcome) {
        self.change(op, |entry| {
            entry.finished_at = Some(Instant::now());
            entry.info.send_modify(|info| {
                info.state = OperationState::Finished;
                info.outcome = Some(outcome);
            });
        });
    }

    /// Cancels the token of a running operation.
    pub fn cancel(&self, op: OperationId) {
        self.change(op, |entry| entry.stop.cancel());
    }

    /// Nothing happens to one that has ended.
    fn change(&self, op: OperationId, change: impl FnOnce(&mut Entry)) {
        let mut entries = self.entries();
        let entry = entries.get_mut(&op);
        if let Some(entry) = entry.filter(|it| it.finished_at.is_none()) {
            change(entry);
        }
    }

    #[must_use]
    pub fn get(&self, op: OperationId) -> Option<OperationInfo> {
        self.entries().get(&op).map(|it| it.info.borrow().clone())
    }

    /// Every operation still in the registry, oldest first.
    #[must_use]
    pub fn list(&self) -> Vec<OperationInfo> {
        let entries = self.entries();
        let mut all: Vec<_> = entries
            .values()
            .map(|it| it.info.borrow().clone())
            .collect();
        // Ids are time-ordered (v7), so this is start order.
        all.sort_by_key(|info| info.op_id);
        all
    }

    /// Whether anything goes on.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.entries().values().any(|it| it.finished_at.is_none())
    }

    /// Breaks off everything but `last`, the end of the program itself, and waits until it is
    /// over.
    pub(crate) async fn wind_up(&self, last: OperationId) {
        let mut running = self.list();
        running.retain(|info| info.op_id != last && info.state == OperationState::Running);
        for info in &running {
            self.cancel(info.op_id);
        }
        let deadline = Instant::now() + ENDS_IN;
        for OperationInfo { op_id, .. } in running {
            let left = deadline.saturating_duration_since(Instant::now());
            if self.wait(op_id, left).await == Err(WaitError::Timeout) {
                tracing::warn!(%op_id, "an operation does not end");
            }
        }
    }

    pub async fn wait(
        &self,
        op: OperationId,
        patience: Duration,
    ) -> Result<OperationOutcome, WaitError> {
        let info = self.entries().get(&op).map(|it| it.info.subscribe());
        let mut info = info.ok_or(WaitError::Unknown)?;
        let ended = info.wait_for(|info| info.outcome.is_some());
        let ended = timeout(patience, ended).await;
        let ended = ended.map_err(|_| WaitError::Timeout)?;
        let outcome = ended.ok().and_then(|info| info.outcome.clone());
        outcome.ok_or(WaitError::Unknown)
    }
}
