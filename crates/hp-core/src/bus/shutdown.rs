//! The end of the program: who asks for it, what is closed on the way and what comes after.

use std::sync::{Arc, Mutex, PoisonError};

use hp_domain::command::app::AppQuit;
use hp_domain::command::registry::CommandName;
use hp_domain::command::{Caller, CommandBus, Envelope, OperationOutcome, OperationRef, Reply};
use hp_domain::error::CommandError;
use hp_domain::event::{OperationProgress, ProgressDetail, StepKind};
use hp_domain::id::{OperationId, RequestId};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::Core;
use crate::error::{CoreError, command_error};
use crate::updates::AfterQuit;

/// Fires once when the application has finished its shutdown work and may exit.
#[derive(Debug, Clone, Default)]
pub struct ShutdownSignal {
    fired: CancellationToken,
    after: Arc<Mutex<Option<AfterQuit>>>,
}

impl ShutdownSignal {
    pub fn trigger(&self) {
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
        let after = self.after.lock();
        after.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Call before the end begins.
    pub fn follow_with(&self, after: AfterQuit) {
        let mut slot = self.after.lock().unwrap_or_else(PoisonError::into_inner);
        *slot = Some(after);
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
        let core = self.clone();
        tokio::spawn(async move { core.shut_down(op_id).await });
        Ok(Reply::Started(OperationRef {
            op_id,
            already_running: false,
        }))
    }

    /// Refuses while a browser is open or something is done with the data of a profile.
    pub(super) async fn make_sure_idle(&self) -> Result<(), CoreError> {
        let sessions = self.inner.sessions.list();
        if sessions.iter().any(|session| session.state.is_active()) {
            return Err(CoreError::ProfileRunning);
        }
        if self.inner.registry.is_busy().await {
            return Err(CoreError::AtWork);
        }
        Ok(())
    }

    /// Ends the program for something that has to come after it.
    pub(super) fn end_with(&self, after: AfterQuit) {
        self.inner.shutdown.follow_with(after);
        let core = self.clone();
        tokio::spawn(async move { quit(&core, core.shutdown_signal(), Caller::System).await });
    }

    async fn shut_down(&self, op_id: OperationId) {
        let report = |fraction: f32| OperationProgress {
            op_id,
            step: StepKind::Shutdown,
            step_index: 0,
            step_count: 1,
            fraction: Some(fraction),
            detail: ProgressDetail::None,
        };
        self.inner.registry.progress(report(0.0)).await;
        self.inner.agents.wind_up().await;
        self.inner.registry.wind_up(op_id).await;
        self.inner.sessions.wind_up().await;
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
