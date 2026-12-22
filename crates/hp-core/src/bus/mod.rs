//! The command pipeline (01 §4.3): request cache, visibility, confirmation, the per-caller limit,
//! execution and the event channel.

mod deps;
mod execute;
mod shutdown;
mod start;
mod upkeep;

use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use hp_domain::command::registry::CommandName;
use hp_domain::command::{
    BusFuture, Caller, Command, CommandBus, CommandMeta, Envelope, OperationOutcome, Reply,
};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::event::CoreEvent;
use hp_domain::id::{OperationId, RequestId};
use hp_domain::{AgentId, Clock};
use tokio::sync::{Mutex as AsyncMutex, Semaphore, broadcast};

use crate::agents::AgentsService;
use crate::app_env::AppEnv;
use crate::checks::ChecksService;
use crate::engines::EnginesService;
use crate::extensions::ExtensionsService;
use crate::network::NetworkService;
use crate::operations::{OperationRegistry, WaitError};
use crate::places::Places;
use crate::profiles::ProfilesService;
use crate::request_cache::{CacheKey, RequestCache};
use crate::routes::RoutesService;
use crate::sessions::SessionsService;
use crate::settings::SettingsService;
use crate::subscriptions::SubscriptionsService;
use crate::tools::ToolsService;
use crate::transfer::TransferService;
use crate::updates::UpdatesService;
use crate::way_out::ProgramWay;

pub use deps::CoreDeps;
#[cfg(feature = "test-support")]
pub use deps::TestHooks;
pub use shutdown::{ShutdownSignal, quit};

struct Inner {
    agents: AgentsService,
    tools: ToolsService,
    subscriptions: SubscriptionsService,
    extensions: ExtensionsService,
    transfer: TransferService,
    updates: UpdatesService,
    store: hp_store::Store,
    settings: SettingsService,
    clock: Arc<dyn Clock>,
    profiles: ProfilesService,
    engines: EnginesService,
    sessions: SessionsService,
    network: NetworkService,
    checks: ChecksService,
    places: Places,
    routes: RoutesService,
    way_out: ProgramWay,
    env: Arc<AppEnv>,
    registry: OperationRegistry,
    shutdown: ShutdownSignal,
    /// The running `app_quit`, so a second call joins it instead of starting another.
    quit_op: AsyncMutex<Option<OperationId>>,
    events: broadcast::Sender<CoreEvent>,
    cache: Mutex<RequestCache>,
    cli_slots: Arc<Semaphore>,
    #[cfg(feature = "test-support")]
    hooks: TestHooks,
    #[cfg(feature = "test-support")]
    calls: Mutex<std::collections::HashMap<&'static str, u64>>,
}

#[derive(Clone)]
pub struct Core {
    inner: Arc<Inner>,
}

/// For those the core itself keeps: they must not keep it.
pub(crate) struct WeakCore(Weak<Inner>);

impl WeakCore {
    pub fn upgrade(&self) -> Option<Core> {
        self.0.upgrade().map(|inner| Core { inner })
    }
}

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core").finish_non_exhaustive()
    }
}

fn unknown_operation(op_id: OperationId) -> CommandError {
    CommandError::new(
        ErrorCode::ValidationError,
        [
            ("field", "op_id"),
            ("value", op_id.to_string().as_str()),
            ("reason", "unknown or expired operation"),
        ],
    )
}

fn unknown_command(name: &str) -> CommandError {
    CommandError::new(
        ErrorCode::ValidationError,
        [("field", "command"), ("value", name)],
    )
}

/// Checks that depend only on the command and who calls it (01 §4.3, steps 3 and 4).
fn gate(
    meta: CommandMeta,
    name: CommandName,
    caller: &Caller,
    confirmed: bool,
) -> Result<(), CommandError> {
    if meta.ui_only && *caller != Caller::Ui {
        return Err(unknown_command(name.as_str()));
    }
    let may_proceed = match caller {
        // The interface confirms before it calls; the core does not ask twice.
        Caller::Ui | Caller::System => true,
        // Whoever lets agents in has asked the person already (`AgentsService`).
        Caller::Cli | Caller::Mcp { .. } => confirmed,
    };
    if meta.dangerous && !may_proceed {
        return Err(CommandError::new(
            ErrorCode::ConfirmationRequired,
            [("command", name.as_str())],
        ));
    }
    Ok(())
}

fn caller_label(caller: &Caller) -> &'static str {
    match caller {
        Caller::Ui => "ui",
        Caller::Cli => "cli",
        Caller::Mcp { .. } => "mcp",
        Caller::System => "system",
    }
}

impl Core {
    #[must_use]
    pub fn settings(&self) -> &SettingsService {
        &self.inner.settings
    }

    #[must_use]
    pub fn registry(&self) -> &OperationRegistry {
        &self.inner.registry
    }

    /// Fires when `app_quit` has closed the store.
    #[must_use]
    pub fn shutdown_signal(&self) -> &ShutdownSignal {
        &self.inner.shutdown
    }

    /// Does the `work` in a browser with the fingerprint and the way of the profile.
    #[cfg(feature = "test-support")]
    pub async fn in_a_strange_browser<W, T>(
        &self,
        id: hp_domain::ProfileId,
        work: impl FnOnce(hp_automation::Driver) -> W + Send,
    ) -> Result<T, hp_domain::session::LaunchProblem>
    where
        W: Future<Output = Result<T, hp_automation::DriveError>> + Send,
    {
        let done = self.inner.sessions.in_a_strange_browser(id, work).await;
        done.map(|(_, answer)| answer)
    }

    /// How many times the handler of `name` ran (a cached repeat does not run it).
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn handler_calls(&self, name: &str) -> u64 {
        let calls = self
            .inner
            .calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        calls.get(name).copied().unwrap_or(0)
    }

    fn cached(&self, key: &CacheKey) -> Option<Reply> {
        let mut cache = self
            .inner
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        cache.get(key)
    }

    fn remember(&self, key: CacheKey, reply: &Reply) {
        let mut cache = self
            .inner
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        cache.insert(key, reply.clone());
    }

    async fn run(&self, env: Envelope) -> Result<Reply, CommandError> {
        let key = CacheKey::new(&env.caller, env.request_id);
        if let Some(reply) = self.cached(&key) {
            tracing::debug!(request_id = %env.request_id, "repeated request answered from the cache");
            return Ok(reply);
        }
        let name = env.command.name();
        gate(env.command.meta(), name, &env.caller, env.confirmed)?;
        let _slot = match env.caller {
            Caller::Cli => Some(
                Arc::clone(&self.inner.cli_slots)
                    .try_acquire_owned()
                    .map_err(|_| CommandError::new(ErrorCode::Busy, []))?,
            ),
            _ => None,
        };
        tracing::debug!(
            command = name.as_str(),
            caller = caller_label(&env.caller),
            request_id = %env.request_id,
            "dispatching command"
        );
        let reply = self.execute(&env.caller, env.command).await?;
        self.remember(key, &reply);
        Ok(reply)
    }

    fn publish_profiles(&self) {
        self.publish(CoreEvent::ProfilesChanged {
            revision: self.inner.profiles.bump(),
        });
    }

    /// Does a command of the program itself.
    pub(crate) async fn dispatch_ours(&self, command: Command) -> Result<Reply, CommandError> {
        let envelope = Envelope {
            request_id: RequestId::new(),
            caller: Caller::System,
            command,
            confirmed: true,
        };
        self.dispatch(envelope).await
    }

    /// The site of the page a command is for.
    pub(crate) fn site_of(&self, command: &Command, caller: &Caller) -> Option<String> {
        let name = command.name().as_str();
        if !["page_", "dialog_"]
            .iter()
            .any(|part| name.starts_with(part))
        {
            return None;
        }
        let params = command.params();
        let id = params["profile_id"].as_str()?.parse().ok()?;
        let tab = params["tab_id"].as_str().and_then(|tab| tab.parse().ok());
        let task = self.inner.sessions.pages(id, caller).ok()?;
        task.pages.site(&task.worker, tab)
    }

    pub(crate) fn is_with_person(&self, ids: &[hp_domain::ProfileId]) -> bool {
        self.inner.sessions.with_person(ids)
    }

    pub(crate) fn dismiss_agents(&self, agent: Option<AgentId>) {
        self.inner.sessions.dismiss_agents(agent);
    }

    pub(crate) fn publish(&self, event: CoreEvent) {
        // No subscriber is not an error: events are for whoever listens.
        let _ = self.inner.events.send(event);
    }
}

impl CommandBus for Core {
    fn dispatch(&self, env: Envelope) -> BusFuture<'_, Reply> {
        Box::pin(self.run(env))
    }

    fn wait(&self, op: OperationId, timeout: Duration) -> BusFuture<'_, OperationOutcome> {
        Box::pin(async move {
            match self.inner.registry.wait(op, timeout).await {
                Ok(outcome) => Ok(outcome),
                Err(WaitError::Unknown) => Err(unknown_operation(op)),
                Err(WaitError::Timeout) => Err(CommandError::new(
                    ErrorCode::Timeout,
                    [
                        ("step", "wait"),
                        ("seconds", timeout.as_secs().to_string().as_str()),
                    ],
                )),
            }
        })
    }

    fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.inner.events.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use hp_domain::command::{CommandKind, LimiterClass, TargetKind};

    use super::*;

    const META: CommandMeta = CommandMeta {
        read_only: false,
        dangerous: false,
        kind: CommandKind::Immediate,
        target: TargetKind::None,
        limiter: LimiterClass::None,
        ui_only: false,
        slow: false,
    };
    const NAME: CommandName = CommandName::SettingsGeneralSet;

    fn mcp() -> Caller {
        Caller::Mcp {
            agent_id: AgentId::new(),
            name: "c".to_owned(),
        }
    }

    #[test]
    fn dangerous_command_needs_yes_from_cli() {
        let meta = CommandMeta {
            dangerous: true,
            ..META
        };
        let refused = gate(meta, NAME, &Caller::Cli, false).unwrap_err();
        assert_eq!(refused.code, ErrorCode::ConfirmationRequired);
        assert!(gate(meta, NAME, &Caller::Cli, true).is_ok());
        assert!(gate(meta, NAME, &Caller::Ui, false).is_ok());
        assert!(gate(meta, NAME, &Caller::System, false).is_ok());
        assert!(gate(meta, NAME, &mcp(), true).is_ok());
        assert!(gate(meta, NAME, &mcp(), false).is_err());
    }

    #[test]
    fn ui_only_command_is_unknown_to_everyone_but_the_ui() {
        let meta = CommandMeta {
            ui_only: true,
            ..META
        };
        for caller in [Caller::Cli, Caller::System, mcp()] {
            let refused = gate(meta, NAME, &caller, true).unwrap_err();
            assert_eq!(refused.code, ErrorCode::ValidationError, "{caller:?}");
        }
        assert!(gate(meta, NAME, &Caller::Ui, false).is_ok());
    }
}
