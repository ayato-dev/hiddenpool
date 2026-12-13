//! The command pipeline (01 §4.3, M1 scope): request cache, visibility, confirmation, the
//! per-caller limit, execution and the event channel.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use hp_domain::Clock;
use hp_domain::command::registry::CommandName;
use hp_domain::command::settings::{SettingsGeneralGet, SettingsGeneralSet};
use hp_domain::command::system::{SystemSnapshotOutput, SystemStatusOutput};
use hp_domain::command::{
    Caller, Command, CommandBus, CommandMeta, Envelope, OperationOutcome, Reply,
};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::event::CoreEvent;
use hp_domain::id::OperationId;
use serde::Serialize;
use tokio::sync::{Semaphore, broadcast};

use crate::error::{CoreError, command_error};
use crate::request_cache::{CacheKey, RequestCache};
use crate::settings::SettingsService;
use hp_domain::command::BusFuture;

const EVENT_CAPACITY: usize = 4096;
const CACHE_TTL: Duration = Duration::from_secs(600);
const CACHE_CAPACITY: usize = 10_000;
/// Commands one CLI caller may have in flight (01 §4.3); the UI has no limit.
const CLI_IN_FLIGHT: usize = 8;

#[cfg(feature = "test-support")]
type Gate = Arc<
    dyn Fn(CommandName) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
        + Send
        + Sync,
>;

/// Test-only points inside the pipeline.
#[cfg(feature = "test-support")]
#[derive(Clone, Default)]
pub struct TestHooks {
    before_handler: Option<Gate>,
}

#[cfg(feature = "test-support")]
impl std::fmt::Debug for TestHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestHooks").finish_non_exhaustive()
    }
}

#[cfg(feature = "test-support")]
impl TestHooks {
    /// Makes every call of `name` wait for `delay` before its handler runs.
    #[must_use]
    pub fn delay(name: CommandName, delay: Duration) -> Self {
        Self {
            before_handler: Some(Arc::new(move |called| {
                Box::pin(async move {
                    if called == name {
                        tokio::time::sleep(delay).await;
                    }
                })
            })),
        }
    }
}

/// What the core is built from.
pub struct CoreDeps {
    pub store: hp_store::Store,
    pub clock: Arc<dyn Clock>,
    pub settings: SettingsService,
    #[cfg(feature = "test-support")]
    hooks: TestHooks,
}

impl std::fmt::Debug for CoreDeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreDeps").finish_non_exhaustive()
    }
}

impl CoreDeps {
    #[must_use]
    pub fn new(store: hp_store::Store, clock: Arc<dyn Clock>, settings: SettingsService) -> Self {
        Self {
            store,
            clock,
            settings,
            #[cfg(feature = "test-support")]
            hooks: TestHooks::default(),
        }
    }

    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_hooks(mut self, hooks: TestHooks) -> Self {
        self.hooks = hooks;
        self
    }
}

#[allow(
    dead_code,
    reason = "store and clock are used by the operation registry in the next commit"
)]
struct Inner {
    store: hp_store::Store,
    clock: Arc<dyn Clock>,
    settings: SettingsService,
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

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core").finish_non_exhaustive()
    }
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
        Caller::Cli => confirmed,
        // MCP approval arrives in M8; until then a dangerous command is refused.
        Caller::Mcp { .. } => false,
    };
    if meta.dangerous && !may_proceed {
        return Err(CommandError::new(
            ErrorCode::ConfirmationRequired,
            [("command", name.as_str())],
        ));
    }
    Ok(())
}

fn done<T: Serialize>(output: &T) -> Result<Reply, CommandError> {
    serde_json::to_value(output)
        .map(Reply::Done)
        .map_err(|e| command_error(&CoreError::from(e)))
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
    /// Needs a running tokio runtime.
    pub fn start(deps: CoreDeps) -> Result<Self, CoreError> {
        tokio::runtime::Handle::try_current().map_err(|_| CoreError::NoRuntime)?;
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        Ok(Self {
            inner: Arc::new(Inner {
                store: deps.store,
                clock: deps.clock,
                settings: deps.settings,
                events,
                cache: Mutex::new(RequestCache::new(CACHE_TTL, CACHE_CAPACITY)),
                cli_slots: Arc::new(Semaphore::new(CLI_IN_FLIGHT)),
                #[cfg(feature = "test-support")]
                hooks: deps.hooks,
                #[cfg(feature = "test-support")]
                calls: Mutex::new(std::collections::HashMap::new()),
            }),
        })
    }

    #[must_use]
    pub fn settings(&self) -> &SettingsService {
        &self.inner.settings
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

    async fn execute(&self, caller: &Caller, command: Command) -> Result<Reply, CommandError> {
        let _ = caller;
        #[cfg(feature = "test-support")]
        {
            let name = command.name();
            *self
                .inner
                .calls
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(name.as_str())
                .or_insert(0) += 1;
            if let Some(gate) = &self.inner.hooks.before_handler {
                gate(name).await;
            }
        }
        match command {
            Command::SystemStatus(_) => self.system_status().await,
            Command::SystemSnapshot(_) => self.system_snapshot().await,
            Command::SettingsGeneralGet(SettingsGeneralGet {}) => {
                done(&self.inner.settings.view().await)
            }
            Command::SettingsGeneralSet(request) => self.settings_set(request).await,
            Command::OperationGet(_) | Command::OperationCancel(_) | Command::AppQuit(_) => {
                Err(CommandError::new(ErrorCode::Internal, []))
            }
        }
    }

    async fn system_status(&self) -> Result<Reply, CommandError> {
        done(&SystemStatusOutput {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            limits: self.inner.settings.view().await.file.limits,
            process_count: 0,
        })
    }

    async fn system_snapshot(&self) -> Result<Reply, CommandError> {
        done(&SystemSnapshotOutput {
            operations: Vec::new(),
            settings_revision: self.inner.settings.view().await.revision,
        })
    }

    async fn settings_set(&self, request: SettingsGeneralSet) -> Result<Reply, CommandError> {
        let view = self
            .inner
            .settings
            .set(request)
            .await
            .map_err(|e| command_error(&e))?;
        self.publish(CoreEvent::SettingsChanged {
            revision: view.revision,
        });
        done(&view)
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
        let _ = (op, timeout);
        Box::pin(async { Err(CommandError::new(ErrorCode::Internal, [])) })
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
    };
    const NAME: CommandName = CommandName::SettingsGeneralSet;

    fn mcp() -> Caller {
        Caller::Mcp {
            token_id: "t".to_owned(),
            client_name: "c".to_owned(),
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
        assert!(gate(meta, NAME, &mcp(), true).is_err());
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
