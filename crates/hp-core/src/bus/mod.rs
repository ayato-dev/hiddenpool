//! The command pipeline (01 §4.3): visibility, confirmation, the per-caller limit, execution and
//! the event channel.

mod deps;
mod execute;
mod shutdown;
mod start;
#[cfg(feature = "test-support")]
mod testing;
mod upkeep;

use std::collections::BTreeSet;
use std::sync::{Arc, Weak};
use std::time::Duration;

use hp_domain::agent::{Area, Wish};
use hp_domain::command::cookies::{CookieClear, CookieExport, CookieImport, CookieList};
use hp_domain::command::pages::{PageNavigate, Place, TabOpen};
use hp_domain::command::profiles::ProfilePurge;
use hp_domain::command::registry::CommandName;
use hp_domain::command::routes::{LineResult, RouteImport};
use hp_domain::command::sessions::{ProfileLaunch, ProfileReroute, ProfileStop};
use hp_domain::command::{
    BusFuture, Caller, Command, CommandBus, CommandMeta, Envelope, OperationOutcome, Reply,
};
use hp_domain::cookie::{Cookie, parse_cookies};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::event::CoreEvent;
use hp_domain::id::{OperationId, RequestId};
use hp_domain::page;
use hp_domain::{AgentId, Clock};
use tokio::sync::{Mutex as AsyncMutex, Semaphore, broadcast};

use crate::agents::AgentsService;
use crate::app_env::AppEnv;
use crate::checks::ChecksService;
use crate::engines::EnginesService;
use crate::error::command_error;
use crate::extensions::ExtensionsService;
use crate::network::NetworkService;
use crate::operations::{OperationRegistry, WaitError};
use crate::places::Places;
use crate::profiles::ProfilesService;
use crate::routes::RoutesService;
use crate::sessions::{Purpose, SessionsService};
use crate::settings::SettingsService;
use crate::subscriptions::SubscriptionsService;
use crate::tools::ToolsService;
use crate::transfer::TransferService;
use crate::updates::UpdatesService;
use crate::way_out::ProgramWay;

pub use deps::CoreDeps;
pub use shutdown::{ShutdownSignal, quit};
#[cfg(feature = "test-support")]
pub use testing::TestHooks;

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
    cli_slots: Arc<Semaphore>,
    #[cfg(feature = "test-support")]
    hooks: TestHooks,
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

    fn weak(&self) -> WeakCore {
        WeakCore(Arc::downgrade(&self.inner))
    }

    async fn run(&self, env: Envelope) -> Result<Reply, CommandError> {
        let (name, meta) = (env.command.name(), env.command.meta());
        gate(meta, name, &env.caller, env.confirmed)?;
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
        self.execute(&env.caller, env.command).await
    }

    fn publish_profiles(&self) {
        self.inner.sessions.tell_of_profiles();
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

    /// The site a command is for: the one it goes to, or that of its page.
    pub(crate) async fn site_of(&self, command: &Command, caller: &Caller) -> Option<String> {
        let here = self.site_at(command.place(), caller).await;
        let site = match command {
            Command::PageNavigate(PageNavigate { url, .. }) => Some(page::site(url)),
            Command::TabOpen(TabOpen { url, .. }) => url.as_deref().map(page::site),
            _ => here,
        };
        site.filter(|site| !site.is_empty())
    }

    async fn site_at(&self, place: Option<Place>, caller: &Caller) -> Option<String> {
        let place = place?;
        let task = self.inner.sessions.pages(place.profile_id, caller).ok()?;
        task.pages.site(&task.worker, place.tab_id).await
    }

    /// What an agent wants with a command as things stand now. `None`: it is not for agents.
    pub(crate) async fn wish(&self, command: &Command) -> Option<Wish> {
        let mut wish = command.wish()?;
        let sessions = &self.inner.sessions;
        match command {
            Command::ProfileLaunch(ProfileLaunch {
                profile_ids,
                remove_foreign,
                allow_direct,
                ..
            }) => {
                let work = Purpose::Work;
                if sessions.goes_direct(profile_ids, work, *allow_direct).await {
                    wish.add(Area::Direct);
                }
                // The person has put those extensions there, with whatever they keep.
                if *remove_foreign {
                    wish.add(Area::Delete);
                }
            }
            Command::ProfileStop(ProfileStop { profile_ids, .. })
            | Command::ProfileReroute(ProfileReroute { profile_ids, .. }) => {
                // Whatever the person has not saved there would be lost.
                if sessions.with_person(profile_ids) {
                    wish.add(Area::Delete);
                }
            }
            Command::CookieList(CookieList { profile_id, .. })
            | Command::CookieImport(CookieImport { profile_id, .. })
            | Command::CookieExport(CookieExport { profile_id, .. })
            | Command::CookieClear(CookieClear { profile_id, .. }) => {
                let ids = [*profile_id];
                // A closed profile opens for them, though nobody sees it.
                if sessions.make_sure_closed(&ids).is_ok() {
                    wish.add(Area::Open);
                }
                if sessions.goes_direct(&ids, Purpose::Cookies, false).await {
                    wish.add(Area::Direct);
                }
            }
            _ => {}
        }
        Some(wish)
    }

    /// Writes into the command what it means now, so that a yes is not for what comes later.
    pub(crate) async fn settle(&self, command: Command) -> Result<Command, CommandError> {
        Ok(match command {
            Command::ExtensionAcceptUpdate(mut request) if request.version.is_none() => {
                let id = request.extension_id;
                request.version = self.inner.extensions.newest_version(id).await;
                request.into()
            }
            // About those that have a proxy nobody is asked, and it may be gone when they open.
            Command::ProfileLaunch(mut request) if request.allow_direct => {
                let (sessions, ids) = (&self.inner.sessions, &request.profile_ids);
                request.allow_direct = sessions.goes_direct(ids, Purpose::Work, true).await;
                request.into()
            }
            Command::TrashEmpty(_) => {
                let trashed = self.inner.profiles.trashed().await;
                let profile_ids = trashed.map_err(|error| command_error(&error))?;
                ProfilePurge { profile_ids }.into()
            }
            other => other,
        })
    }

    /// Whose servers or cookies are in the text of a command, which is too secret to be shown.
    pub(crate) async fn names_in(&self, command: &Command) -> Option<(&'static str, Vec<String>)> {
        match command {
            Command::RouteImport(request) => {
                let look = RouteImport {
                    dry_run: true,
                    ..request.clone()
                };
                let found = self.inner.routes.import(look).await.ok()?;
                let lines = found.lines.into_iter();
                let servers = lines.filter_map(|line| match line.result {
                    LineResult::New { way, .. } => way.address(),
                    LineResult::Known { name, .. } => Some(name.into()),
                    _ => None,
                });
                Some(("servers", servers.collect()))
            }
            Command::CookieImport(CookieImport {
                text: Some(text), ..
            }) => {
                let cookies = parse_cookies(text).cookies;
                let sites: BTreeSet<_> = cookies.iter().map(Cookie::site).collect();
                Some(("sites", sites.into_iter().map(str::to_owned).collect()))
            }
            _ => None,
        }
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
    use super::*;

    const META: CommandMeta = CommandMeta::immediate(false);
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
