//! The end of the program: who asks for it, what is closed on the way and what comes after.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hp_domain::command::app::AppQuit;
use hp_domain::command::registry::CommandName;
use hp_domain::command::{Caller, CommandBus, Envelope, OperationOutcome, OperationRef, Reply};
use hp_domain::error::CommandError;
use hp_domain::event::{OperationProgress, ProgressDetail, StepKind};
use hp_domain::id::{OperationId, ProfileId, RequestId};
use hp_domain::update::NeededBy;
use hp_platform::sync::lock;
use serde_json::json;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tokio_util::task::task_tracker::TaskTrackerToken;

use super::Core;
use crate::app_env::AppEnv;
use crate::error::{CoreError, command_error};
use crate::updates::AfterQuit;

/// Whoever has something to save at the end has done it by then, or is stuck.
const SAVES_IN: Duration = Duration::from_secs(10);

/// The end of the program, whoever has asked for it: it is announced, everybody saves what they
/// have, the core does its work, and the program may exit.
#[derive(Debug, Clone, Default)]
pub struct ShutdownSignal {
    announced: CancellationToken,
    savers: TaskTracker,
    fired: CancellationToken,
    after: Arc<Mutex<Option<AfterQuit>>>,
}

impl ShutdownSignal {
    /// The core does its work only after this is dropped.
    pub fn hold(&self) -> TaskTrackerToken {
        self.savers.token()
    }

    /// Announces the end and waits until everybody has saved what they have.
    pub async fn begin(&self) {
        self.announced.cancel();
        self.savers.close();
        if timeout(SAVES_IN, self.savers.wait()).await.is_err() {
            tracing::error!("the program ends, and somebody has not saved everything");
        }
    }

    /// Waits until the end is announced.
    pub async fn begins(&self) {
        self.announced.cancelled().await;
    }

    pub fn trigger(&self) {
        self.announced.cancel();
        self.fired.cancel();
    }

    #[must_use]
    pub fn is_triggered(&self) -> bool {
        self.fired.is_cancelled()
    }

    pub async fn wait(&self) {
        self.fired.cancelled().await;
    }

    /// What is to happen when the program has ended, if it is not simply over.
    #[must_use]
    pub fn after(&self) -> Option<AfterQuit> {
        lock(&self.after).clone()
    }

    /// Call before [`Self::trigger`].
    pub fn follow_with(&self, after: AfterQuit) {
        *lock(&self.after) = Some(after);
    }
}

/// Asks the core to shut down. Should it refuse, `shutdown` is triggered all the same: whoever
/// quits must not be left with a program that cannot be closed.
pub async fn quit(bus: &dyn CommandBus, shutdown: &ShutdownSignal, caller: Caller) {
    let envelope = Envelope {
        request_id: RequestId::new(),
        caller,
        command: AppQuit {}.into(),
        confirmed: true,
    };
    if let Err(e) = bus.dispatch(envelope).await {
        tracing::error!(error = %e, "the core refused to shut down, quitting without it");
        shutdown.trigger();
    }
}

impl Core {
    /// Quitting is an operation with one step; it is not cancellable once started.
    pub(super) async fn app_quit(&self, caller: &Caller) -> Result<Reply, CommandError> {
        let mut running = self.inner.quit_op.lock().await;
        if let Some(op_id) = *running {
            return Ok(Reply::Started(OperationRef {
                op_id,
                already_running: true,
            }));
        }
        let (op_id, _token) = self
            .inner
            .registry
            .start(CommandName::AppQuit.as_str(), caller)
            .await
            .map_err(|e| command_error(&e))?;
        *running = Some(op_id);
        let (core, is_by_system) = (self.clone(), *caller == Caller::System);
        tokio::spawn(async move { core.shut_down(op_id, is_by_system).await });
        Ok(Reply::Started(OperationRef {
            op_id,
            already_running: false,
        }))
    }

    /// Refuses while a browser is open or something is done with the data of a profile.
    pub(super) async fn make_sure_idle(&self) -> Result<(), CoreError> {
        if let Some(open) = self.open_browser() {
            return Err(CoreError::ProfileRunning(open));
        }
        if self.inner.registry.is_busy().await {
            return Err(CoreError::AtWork);
        }
        Ok(())
    }

    /// Who would lose something if the program ended now.
    pub(super) async fn needed_by(&self) -> Option<NeededBy> {
        if self.open_browser().is_some() {
            return Some(NeededBy::Browsers);
        }
        if self.inner.registry.is_busy().await {
            return Some(NeededBy::Work);
        }
        if self
            .with_env(AppEnv::is_another_open)
            .await
            .unwrap_or(false)
        {
            return Some(NeededBy::Another);
        }
        let are_at_work = self.inner.agents.are_at_work();
        are_at_work.then_some(NeededBy::Agents)
    }

    /// One of those that are open, if any is.
    fn open_browser(&self) -> Option<ProfileId> {
        let mut sessions = self.inner.sessions.list().into_iter();
        let open = sessions.find(|session| session.state.is_active());
        open.map(|session| session.profile_id)
    }

    /// Ends the program for something that has to come after it.
    pub(super) fn end_with(&self, after: AfterQuit) {
        self.inner.shutdown.follow_with(after);
        let core = self.clone();
        tokio::spawn(async move { quit(&core, core.shutdown_signal(), Caller::System).await });
    }

    /// `is_by_system`: nobody has closed the program, perhaps the whole computer goes.
    async fn shut_down(&self, op_id: OperationId, is_by_system: bool) {
        let report = |fraction: f32| OperationProgress {
            op_id,
            step: StepKind::Shutdown,
            step_index: 0,
            step_count: 1,
            fraction: Some(fraction),
            detail: ProgressDetail::None,
        };
        self.inner.registry.progress(report(0.0)).await;
        self.inner.shutdown.begin().await;
        self.inner.agents.wind_up().await;
        self.inner.registry.wind_up(op_id).await;
        self.inner.sessions.wind_up().await;
        let updates = &self.inner.updates;
        // Something else may follow already.
        if !is_by_system
            && self.inner.shutdown.after().is_none()
            && self.open_browser().is_none()
            && let Some(version) = updates.take_ready().await
        {
            let after = AfterQuit::Update {
                version,
                starts: false,
            };
            self.inner.shutdown.follow_with(after);
        }
        self.inner.network.wind_up().await;
        let outcome = match self.inner.store.clone().close().await {
            Ok(()) => OperationOutcome::Succeeded(json!({})),
            Err(e) => OperationOutcome::Failed(command_error(&CoreError::from(e))),
        };
        self.inner.registry.progress(report(1.0)).await;
        // The signal goes before the outcome so that whoever waits for the exit can start
        // closing connections while the caller of `app_quit --wait` still gets its answer.
        self.inner.shutdown.trigger();
        self.inner.registry.finish(op_id, outcome).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program that cannot be closed is worse than a lost word.
    #[tokio::test(start_paused = true)]
    async fn nobody_holds_the_end_up_for_ever() {
        let signal = ShutdownSignal::default();
        let _hangs = signal.hold();
        assert!(
            timeout(Duration::from_hours(1), signal.begin())
                .await
                .is_ok()
        );
    }
}
