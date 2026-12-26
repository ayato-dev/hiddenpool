//! The operation registry (01 §4.4): an actor that owns every long-running operation, throttles
//! its progress events and keeps finished results for a while.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use hp_domain::Clock;
use hp_domain::command::system::{OperationInfo, OperationState};
use hp_domain::command::{Caller, OperationOutcome};
use hp_domain::event::{CoreEvent, OperationEvent, OperationProgress};
use hp_domain::id::OperationId;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::error::CoreError;

/// A finished result is kept this long.
const RESULT_TTL: Duration = Duration::from_secs(600);
const MAX_ENTRIES: usize = 20_000;
/// At most 10 progress events per second and operation.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const MAILBOX: usize = 1024;
/// At the end of the program an operation has this long to take back what it has half done.
const ENDS_IN: Duration = Duration::from_secs(30);

/// Why `wait` returned without an outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitError {
    /// The id is not in the registry: never existed, or its result expired.
    Unknown,
    Timeout,
}

enum WaitReply {
    Unknown,
    Done(OperationOutcome),
    Pending(oneshot::Receiver<OperationOutcome>),
}

enum Msg {
    Start {
        id: OperationId,
        command: String,
        token: CancellationToken,
        ack: oneshot::Sender<()>,
    },
    Progress(OperationProgress, oneshot::Sender<()>),
    Finish(OperationId, OperationOutcome, oneshot::Sender<()>),
    Cancel(OperationId, oneshot::Sender<bool>),
    Get(OperationId, oneshot::Sender<Option<OperationInfo>>),
    List(oneshot::Sender<Vec<OperationInfo>>),
    Wait(OperationId, oneshot::Sender<WaitReply>),
}

/// A cheap handle to the registry actor.
#[derive(Debug, Clone)]
pub struct OperationRegistry {
    mailbox: mpsc::Sender<Msg>,
}

impl OperationRegistry {
    /// Starts the actor; it stops when the last handle is dropped. Needs a tokio runtime.
    pub(crate) fn spawn(
        events: broadcast::Sender<CoreEvent>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, CoreError> {
        tokio::runtime::Handle::try_current().map_err(|_| CoreError::NoRuntime)?;
        let (mailbox, inbox) = mpsc::channel(MAILBOX);
        let state = State {
            entries: HashMap::new(),
            finished: VecDeque::new(),
            coalescing: Vec::new(),
            events,
            clock,
        };
        tokio::spawn(run(inbox, state));
        Ok(Self { mailbox })
    }

    async fn ask<T>(&self, msg: impl FnOnce(oneshot::Sender<T>) -> Msg) -> Result<T, CoreError> {
        let (reply, answer) = oneshot::channel();
        self.mailbox
            .send(msg(reply))
            .await
            .map_err(|_| CoreError::RegistryGone)?;
        answer.await.map_err(|_| CoreError::RegistryGone)
    }

    /// Registers a running operation of the command `command`. The token is cancelled by
    /// `operation_cancel`; the operation's task decides how fast it stops and then calls `finish`.
    pub async fn start(
        &self,
        command: &str,
        caller: &Caller,
    ) -> Result<(OperationId, CancellationToken), CoreError> {
        let id = OperationId::new();
        let token = CancellationToken::new();
        let command = command.to_owned();
        let started = token.clone();
        self.ask(|ack| Msg::Start {
            id,
            command,
            token: started,
            ack,
        })
        .await?;
        tracing::debug!(op_id = %id, caller = ?caller, "operation registered");
        Ok((id, token))
    }

    /// Reports progress. Returns once the registry has taken the value into account, so a
    /// caller that reports in a loop never runs ahead of the throttle.
    pub async fn progress(&self, progress: OperationProgress) {
        let _ = self.ask(|ack| Msg::Progress(progress, ack)).await;
    }

    /// Records the outcome; the first call wins.
    pub async fn finish(&self, op: OperationId, outcome: OperationOutcome) {
        let _ = self.ask(|ack| Msg::Finish(op, outcome, ack)).await;
    }

    /// Cancels the token of a running operation; `false` when it is finished or unknown.
    pub async fn cancel(&self, op: OperationId) -> bool {
        self.ask(|reply| Msg::Cancel(op, reply))
            .await
            .unwrap_or(false)
    }

    pub async fn get(&self, op: OperationId) -> Option<OperationInfo> {
        self.ask(|reply| Msg::Get(op, reply)).await.ok().flatten()
    }

    /// Every operation still in the registry, oldest first.
    pub async fn list(&self) -> Vec<OperationInfo> {
        self.ask(Msg::List).await.unwrap_or_default()
    }

    async fn running(&self) -> Vec<OperationId> {
        let mut all = self.list().await;
        all.retain(|info| info.state == OperationState::Running);
        all.into_iter().map(|info| info.op_id).collect()
    }

    /// Whether anything goes on.
    pub async fn is_busy(&self) -> bool {
        !self.running().await.is_empty()
    }

    /// Breaks off everything but `last`, the end of the program itself, and waits until it is
    /// over.
    pub(crate) async fn wind_up(&self, last: OperationId) {
        let mut running = self.running().await;
        running.retain(|op| *op != last);
        for op in &running {
            self.cancel(*op).await;
        }
        let deadline = Instant::now() + ENDS_IN;
        for op in running {
            let left = deadline.saturating_duration_since(Instant::now());
            if self.wait(op, left).await == Err(WaitError::Timeout) {
                tracing::warn!(op_id = %op, "an operation does not end");
            }
        }
    }

    pub async fn wait(
        &self,
        op: OperationId,
        timeout: Duration,
    ) -> Result<OperationOutcome, WaitError> {
        let reply = self
            .ask(|reply| Msg::Wait(op, reply))
            .await
            .map_err(|_| WaitError::Unknown)?;
        match reply {
            WaitReply::Unknown => Err(WaitError::Unknown),
            WaitReply::Done(outcome) => Ok(outcome),
            WaitReply::Pending(outcome) => match tokio::time::timeout(timeout, outcome).await {
                Ok(Ok(outcome)) => Ok(outcome),
                Ok(Err(_)) => Err(WaitError::Unknown),
                Err(_) => Err(WaitError::Timeout),
            },
        }
    }
}

struct Entry {
    info: OperationInfo,
    token: CancellationToken,
    last_emit: Option<Instant>,
    /// The newest progress that the throttle held back.
    held: Option<OperationProgress>,
    finished_at: Option<Instant>,
    waiters: Vec<oneshot::Sender<OperationOutcome>>,
}

struct State {
    entries: HashMap<OperationId, Entry>,
    /// Finished operations, oldest first: the order of expiry and of eviction.
    finished: VecDeque<(OperationId, Instant)>,
    /// Operations that hold a progress value back.
    coalescing: Vec<OperationId>,
    events: broadcast::Sender<CoreEvent>,
    clock: Arc<dyn Clock>,
}

async fn run(mut inbox: mpsc::Receiver<Msg>, mut state: State) {
    loop {
        let due = state.next_flush();
        tokio::select! {
            msg = inbox.recv() => {
                let Some(msg) = msg else { break };
                state.sweep();
                state.handle(msg);
            }
            () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                state.flush_due();
            }
        }
    }
}

impl State {
    fn emit(&self, event: OperationEvent) {
        let _ = self.events.send(CoreEvent::Operation(event));
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Start {
                id,
                command,
                token,
                ack,
            } => {
                self.start(id, command, token);
                let _ = ack.send(());
            }
            Msg::Progress(progress, ack) => {
                self.progress(progress);
                let _ = ack.send(());
            }
            Msg::Finish(id, outcome, ack) => {
                self.finish(id, outcome);
                let _ = ack.send(());
            }
            Msg::Cancel(id, reply) => {
                let running = self
                    .entries
                    .get(&id)
                    .filter(|e| e.finished_at.is_none())
                    .map(|e| e.token.cancel())
                    .is_some();
                let _ = reply.send(running);
            }
            Msg::Get(id, reply) => {
                let _ = reply.send(self.entries.get(&id).map(|e| e.info.clone()));
            }
            Msg::List(reply) => {
                let mut all: Vec<_> = self.entries.values().map(|e| e.info.clone()).collect();
                // Ids are time-ordered (v7), so this is start order.
                all.sort_by_key(|info| info.op_id);
                let _ = reply.send(all);
            }
            Msg::Wait(id, reply) => {
                let answer = match self.entries.get_mut(&id) {
                    None => WaitReply::Unknown,
                    Some(entry) => {
                        if let Some(outcome) = &entry.info.outcome {
                            WaitReply::Done(outcome.clone())
                        } else {
                            let (tx, rx) = oneshot::channel();
                            entry.waiters.push(tx);
                            WaitReply::Pending(rx)
                        }
                    }
                };
                let _ = reply.send(answer);
            }
        }
    }

    fn start(&mut self, id: OperationId, command: String, token: CancellationToken) {
        let info = OperationInfo {
            op_id: id,
            command,
            started_at_ms: self.clock.now_ms(),
            state: OperationState::Running,
            progress: None,
            outcome: None,
        };
        self.entries.insert(
            id,
            Entry {
                info,
                token,
                last_emit: None,
                held: None,
                finished_at: None,
                waiters: Vec::new(),
            },
        );
        self.evict_over_capacity();
        self.emit(OperationEvent::Started { op_id: id });
    }

    fn progress(&mut self, progress: OperationProgress) {
        let now = Instant::now();
        let Some(entry) = self.entries.get_mut(&progress.op_id) else {
            return;
        };
        if entry.finished_at.is_some() {
            return;
        }
        entry.info.progress = Some(progress);
        // The last value of a step always goes out, so a step change releases the held one.
        let released = match entry.held {
            Some(held) if held.step != progress.step || held.step_index != progress.step_index => {
                entry.held.take()
            }
            _ => None,
        };
        if let Some(held) = released {
            entry.last_emit = Some(now);
            self.emit(OperationEvent::Progress(held));
        }
        let Some(entry) = self.entries.get_mut(&progress.op_id) else {
            return;
        };
        let may_emit = entry
            .last_emit
            .is_none_or(|at| now.duration_since(at) >= PROGRESS_INTERVAL);
        if may_emit {
            entry.last_emit = Some(now);
            entry.held = None;
            self.coalescing.retain(|id| *id != progress.op_id);
            self.emit(OperationEvent::Progress(progress));
        } else {
            entry.held = Some(progress);
            if !self.coalescing.contains(&progress.op_id) {
                self.coalescing.push(progress.op_id);
            }
        }
    }

    fn finish(&mut self, id: OperationId, outcome: OperationOutcome) {
        let now = Instant::now();
        let Some(entry) = self.entries.get_mut(&id) else {
            return;
        };
        if entry.finished_at.is_some() {
            return;
        }
        let held = entry.held.take();
        entry.finished_at = Some(now);
        entry.info.state = OperationState::Finished;
        entry.info.outcome = Some(outcome.clone());
        for waiter in entry.waiters.drain(..) {
            let _ = waiter.send(outcome.clone());
        }
        self.coalescing.retain(|op| *op != id);
        self.finished.push_back((id, now));
        if let Some(held) = held {
            self.emit(OperationEvent::Progress(held));
        }
        self.emit(OperationEvent::Finished { op_id: id, outcome });
        self.evict_over_capacity();
    }

    fn next_flush(&self) -> Option<Instant> {
        self.coalescing
            .iter()
            .filter_map(|id| self.entries.get(id)?.last_emit)
            .map(|at| at + PROGRESS_INTERVAL)
            .min()
    }

    fn flush_due(&mut self) {
        let now = Instant::now();
        let mut flushed = Vec::new();
        for id in &self.coalescing {
            let Some(entry) = self.entries.get_mut(id) else {
                continue;
            };
            let due = entry
                .last_emit
                .is_none_or(|at| now.duration_since(at) >= PROGRESS_INTERVAL);
            if due && let Some(held) = entry.held.take() {
                entry.last_emit = Some(now);
                flushed.push(held);
            }
        }
        let entries = &self.entries;
        self.coalescing
            .retain(|id| entries.get(id).is_some_and(|e| e.held.is_some()));
        for progress in flushed {
            self.emit(OperationEvent::Progress(progress));
        }
    }

    /// Drops finished results older than the keeping time.
    fn sweep(&mut self) {
        while let Some((id, at)) = self.finished.front().copied() {
            if at.elapsed() < RESULT_TTL {
                break;
            }
            self.finished.pop_front();
            self.entries.remove(&id);
        }
    }

    /// Past the entry limit the oldest finished results go first; running operations stay.
    fn evict_over_capacity(&mut self) {
        while self.entries.len() > MAX_ENTRIES {
            let Some((id, _)) = self.finished.pop_front() else {
                break;
            };
            self.entries.remove(&id);
        }
    }
}
