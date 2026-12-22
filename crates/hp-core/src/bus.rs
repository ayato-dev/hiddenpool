//! The command pipeline (01 §4.3, M1 scope): request cache, visibility, confirmation, the
//! per-caller limit, execution and the event channel.

use std::fmt::Display;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use hp_crypto::password::Effort;
use hp_domain::backup::{Copy, CopyKind};
use hp_domain::command::app::{AppAutostartSet, AppQuit};
use hp_domain::command::engines::{
    EngineCancel, EngineCheck, EngineInstall, EnginePause, EngineRemove,
};
use hp_domain::command::fingerprints::FingerprintOutput;
use hp_domain::command::profiles::{
    Changed, GroupCreate, ProfilesOutput, StageCreate, StageDelete, TagRename,
};
use hp_domain::command::registry::CommandName;
use hp_domain::command::seals::ProfileUnlockOutput;
use hp_domain::command::settings::{SettingsGeneralGet, SettingsGeneralSet};
use hp_domain::command::system::{
    OperationCancel, OperationGet, StorageUsageOutput, SystemReportOutput, SystemSnapshotOutput,
    SystemStatusOutput,
};
use hp_domain::command::{
    Ack, BusFuture, Caller, Command, CommandBus, CommandMeta, Envelope, OperationOutcome,
    OperationRef, Reply,
};
use hp_domain::error::{CommandError, ErrorCode, HasErrorCode};
use hp_domain::event::{CoreEvent, OperationProgress, ProgressDetail, StepKind};
use hp_domain::id::{OperationId, RequestId};
use hp_domain::profile::LaunchMode;
use hp_domain::{AgentId, Clock};
use hp_engines::{EngineIndex, GEO_SOURCE, GeoFiles, Packages, TOOLS};
use hp_extensions::store::Stores;
use hp_platform::keychain::Keychain;
use hp_store::{StoreError, Vault};
use serde::Serialize;
use serde_json::json;
use tokio::sync::{Mutex as AsyncMutex, Semaphore, broadcast, watch};
use tokio_util::sync::CancellationToken;

use crate::agents::AgentsService;
use crate::app_env::AppEnv;
use crate::checks::ChecksService;
use crate::engines::EnginesService;
use crate::error::{CoreError, command_error, page_error};
use crate::extensions::ExtensionsService;
use crate::network::NetworkService;
use crate::operations::{OperationRegistry, WaitError};
use crate::pages::{PagesError, Task, patience};
use crate::places::Places;
use crate::profiles::{ProfileFolders, ProfilesService, ReadComputer};
use crate::request_cache::{CacheKey, RequestCache};
use crate::routes::RoutesService;
use crate::run_state::StateFile;
use crate::seal::{Hears, Measure, SealParts, SealService};
use crate::sessions::{Parts, SessionsService};
use crate::settings::SettingsService;
use crate::subscriptions::SubscriptionsService;
use crate::tools::ToolsService;
use crate::transfer::{TransferParts, TransferProblem, TransferService};
use crate::updates::{AfterQuit, UpdateParts, UpdateSource, UpdatesService};
use crate::way_out::ProgramWay;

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
    pub env: AppEnv,
    pub index: EngineIndex,
    pub computer: ReadComputer,
    pub keychain: Arc<dyn Keychain>,
    geo_source: String,
    stores: Stores,
    /// The list of the programs that ways need.
    tools: String,
    updates: UpdateSource,
    system_proxy: fn() -> Option<String>,
    measure_password: Measure,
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
    pub fn new(
        store: hp_store::Store,
        clock: Arc<dyn Clock>,
        settings: SettingsService,
        env: AppEnv,
        index: EngineIndex,
        computer: ReadComputer,
        keychain: Arc<dyn Keychain>,
    ) -> Self {
        Self {
            store,
            clock,
            settings,
            env,
            index,
            computer,
            keychain,
            geo_source: GEO_SOURCE.to_owned(),
            stores: Stores::default(),
            tools: TOOLS.to_owned(),
            updates: UpdateSource::default(),
            system_proxy: hp_platform::os::system_proxy,
            measure_password: Effort::measure,
            #[cfg(feature = "test-support")]
            hooks: TestHooks::default(),
        }
    }

    /// Another place to get the base of addresses from.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_geo_source(mut self, url: &str) -> Self {
        url.clone_into(&mut self.geo_source);
        self
    }

    /// Another place for newer versions, with the key of another author.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_updates(mut self, source: UpdateSource) -> Self {
        self.updates = source;
        self
    }

    /// Other stores of extensions than the real ones.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_stores(mut self, stores: Stores) -> Self {
        self.stores = stores;
        self
    }

    /// The programs that ways need are looked for where nobody answers, and Windows has no
    /// proxy: a test never goes to the internet.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn alone(mut self) -> Self {
        self.tools = self.tools.replace("https://", "http://127.0.0.1:1/");
        self.system_proxy = || None;
        // A real password takes a second, and tests have many of them.
        self.measure_password = || {
            Ok(Effort {
                memory_kib: 64,
                passes: 1,
                lanes: 1,
                ..Effort::new(1)?
            })
        };
        self
    }

    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_system_proxy(mut self, read: fn() -> Option<String>) -> Self {
        self.system_proxy = read;
        self
    }

    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_hooks(mut self, hooks: TestHooks) -> Self {
        self.hooks = hooks;
        self
    }
}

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

    fn follow_with(&self, after: AfterQuit) {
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

fn done<T: Serialize>(output: &T) -> Result<Reply, CommandError> {
    serde_json::to_value(output)
        .map(Reply::Done)
        .map_err(|e| command_error(&CoreError::from(e)))
}

async fn answer<T, E>(work: impl Future<Output = Result<T, E>>) -> Result<Reply, CommandError>
where
    T: Serialize,
    E: HasErrorCode + Display,
{
    done(&work.await.map_err(|e| command_error(&e))?)
}

/// The answer of a page. The work is made and kept apart from the other commands: all of them
/// together would not fit into the stack of a thread.
async fn paged<P, T, W>(
    pages: Result<P, PagesError>,
    work: impl FnOnce(P) -> W,
) -> Result<Reply, CommandError>
where
    T: Serialize,
    W: Future<Output = Result<T, PagesError>>,
{
    let done_with = async { Box::pin(work(pages?)).await };
    done(&done_with.await.map_err(|error| page_error(&error))?)
}

async fn counted<E>(work: impl Future<Output = Result<usize, E>>) -> Result<Changed, E> {
    work.await.map(|count| Changed { count })
}

/// Empties the bin of what has lain there longer than the settings allow (08 §5). Ends with
/// the core.
async fn keep_trash_tidy(core: Weak<Inner>) {
    const FIRST: Duration = Duration::from_secs(60);
    const EVERY: Duration = Duration::from_hours(6);
    let mut pause = FIRST;
    loop {
        tokio::time::sleep(pause).await;
        pause = EVERY;
        let Some(core) = core.upgrade().map(|inner| Core { inner }) else {
            return;
        };
        let profiles = &core.inner.profiles;
        if let Err(e) = profiles.tidy_folders().await {
            tracing::warn!(error = %e, "cannot tidy the folders of deleted profiles");
        }
        let Some(days) = core.inner.settings.view().await.db.trash_retention_days else {
            continue;
        };
        match profiles.purge_older_than(days).await {
            Ok(purged) if purged.count > 0 => {
                tracing::info!(count = purged.count, "expired profiles left the bin");
                core.publish(CoreEvent::ProfilesChanged {
                    revision: profiles.bump(),
                });
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "cannot empty the bin"),
        }
    }
}

#[allow(clippy::cast_precision_loss, reason = "a part of a whole for a stripe")]
fn moved(op_id: OperationId, done: u64, total: u64) -> OperationProgress {
    OperationProgress {
        op_id,
        step: StepKind::Transfer,
        step_index: 0,
        step_count: 1,
        fraction: (total > 0).then(|| (done as f32 / total as f32).min(1.)),
        detail: ProgressDetail::Bytes { done, total },
    }
}

fn caller_label(caller: &Caller) -> &'static str {
    match caller {
        Caller::Ui => "ui",
        Caller::Cli => "cli",
        Caller::Mcp { .. } => "mcp",
        Caller::System => "system",
    }
}

/// Copies the database once a day, if the person has not switched it off (08 §2.11). Ends with
/// the core.
async fn keep_copies(core: Weak<Inner>) {
    const EVERY: Duration = Duration::from_hours(1);
    const DAY_MS: i64 = 24 * 60 * 60 * 1000;
    /// With less than this on the disk the last bytes are for something else.
    const SPARE: u64 = 200 << 20;
    let mut pause = Duration::from_mins(1);
    loop {
        tokio::time::sleep(pause).await;
        pause = EVERY;
        let Some(inner) = core.upgrade() else {
            return;
        };
        if !inner.settings.view().await.db.backup_daily {
            continue;
        }
        let data = &inner.env.roots.data;
        let copies = hp_store::copies(data);
        let last = copies.iter().find(|copy| copy.kind == CopyKind::Daily);
        let is_old = |copy: &Copy| inner.clock.now_ms() - copy.created_at >= DAY_MS;
        if !last.is_none_or(is_old) {
            continue;
        }
        if hp_platform::os::free_space(data).is_some_and(|free| free < SPARE) {
            tracing::warn!("no room for the daily copy of the database");
            continue;
        }
        if let Err(error) = inner.store.back_up(data, CopyKind::Daily).await {
            tracing::error!(%error, "no daily copy of the database");
        }
    }
}

/// What is brought from the network into a folder of the components. Leftovers of the last time
/// are tidied away.
fn packages_in(
    env: &AppEnv,
    index: EngineIndex,
    folder: &str,
    way_out: &ProgramWay,
    events: &broadcast::Sender<CoreEvent>,
    news: CoreEvent,
) -> Packages {
    let events = events.clone();
    let packages = Packages::new(
        index,
        env.roots.components.join(folder),
        env.roots.data.join("downloads"),
        Arc::new(way_out.clone()),
        move || {
            // No subscriber is not an error: events are for whoever listens.
            let _ = events.send(news.clone());
        },
    );
    let leftovers = packages.clone();
    tokio::task::spawn_blocking(move || leftovers.tidy());
    packages
}

impl Core {
    /// Needs a running tokio runtime.
    pub fn start(deps: CoreDeps) -> Result<Self, CoreError> {
        tokio::runtime::Handle::try_current().map_err(|_| CoreError::NoRuntime)?;
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let registry = OperationRegistry::spawn(events.clone(), Arc::clone(&deps.clock))?;
        let folders = ProfileFolders::new(deps.env.roots.profiles.clone());
        let profiles = ProfilesService::new(
            deps.store.clone(),
            Arc::clone(&deps.clock),
            folders.clone(),
            deps.index.clone(),
            deps.computer,
        );
        let state = Arc::new(StateFile::open(&deps.env.roots.data));
        let sid = hp_platform::instance::current_user_sid()?;
        let instance = hp_platform::instance::instance_id(&sid, &deps.env.roots.data);
        let vault = Vault::new(deps.store.clone(), deps.keychain, &instance);
        let clock = Arc::clone(&deps.clock);
        let agents = AgentsService::new(
            deps.store.clone(),
            Arc::clone(&clock),
            events.clone(),
            &deps.env,
            &instance,
        );
        let (seal_vault, transfer_vault) = (vault.clone(), vault.clone());
        let index = deps.index.clone();
        let routes = RoutesService::new(
            deps.store.clone(),
            vault.clone(),
            events.clone(),
            deps.system_proxy,
        );
        let network = NetworkService::new(
            &deps.env,
            instance,
            routes.clone(),
            Arc::clone(&state),
            events.clone(),
        );
        let way_out = ProgramWay::new(deps.settings.clone(), network.clone());
        let bring = |index, folder: &str, news: CoreEvent| {
            packages_in(&deps.env, index, folder, &way_out, &events, news)
        };
        let packages = bring(deps.index, "engines", CoreEvent::EnginesChanged);
        let tools = EngineIndex::parse(&deps.tools)?;
        let tools = bring(tools, "tools", CoreEvent::RoutesChanged);
        let tools = ToolsService::new(tools);
        network.use_tools(tools.clone());
        let news = events.clone();
        let files = GeoFiles::from_source(
            &deps.geo_source,
            deps.env.roots.data.join("geo"),
            deps.env.roots.data.join("downloads"),
            Arc::new(way_out.clone()),
            move || {
                let _ = news.send(CoreEvent::RoutesChanged);
            },
        );
        let subscriptions = SubscriptionsService::new(
            deps.store.clone(),
            vault,
            Arc::new(way_out.clone()),
            Arc::clone(&deps.clock),
            events.clone(),
        );
        subscriptions.keep_fresh();
        let extensions = ExtensionsService::new(
            deps.store.clone(),
            packages.clone(),
            Arc::new(way_out.clone()),
            Arc::clone(&deps.clock),
            events.clone(),
            deps.stores,
            deps.env.roots.data.join("extensions"),
        );
        extensions.keep_fresh();
        let places = Places::new(files, Arc::clone(&deps.clock));
        let checks = ChecksService::new(
            deps.store.clone(),
            network.clone(),
            places.clone(),
            tools.clone(),
            Arc::clone(&deps.clock),
            events.clone(),
        );
        let seals = SealService::new(SealParts {
            store: deps.store.clone(),
            vault: seal_vault,
            folders: folders.clone(),
            clock: Arc::clone(&deps.clock),
            running: state.still_open(),
            measure: deps.measure_password,
        });
        let parts = Parts {
            seals: seals.clone(),
            checks: checks.clone(),
            places: places.clone(),
            store: deps.store.clone(),
            clock: Arc::clone(&deps.clock),
            settings: deps.settings.clone(),
            profiles: profiles.clone(),
            folders: folders.clone(),
            packages: packages.clone(),
            extensions: extensions.clone(),
            network: network.clone(),
            state,
            events: events.clone(),
        };
        let sessions = SessionsService::new(parts);
        sessions.find_again();
        sessions.seal_what_is_left();
        let transfer = TransferService::new(TransferParts {
            store: deps.store.clone(),
            vault: transfer_vault,
            clock: deps.clock,
            folders,
            index,
            extensions: extensions.clone(),
            seals,
            sessions: sessions.clone(),
        });
        let updates = UpdatesService::new(UpdateParts {
            store: deps.store.clone(),
            settings: deps.settings.clone(),
            way_out: Arc::new(way_out.clone()),
            clock: Arc::clone(&clock),
            events: events.clone(),
            source: deps.updates,
            exe: deps.env.exe.clone(),
            data: deps.env.roots.data.clone(),
            version: deps.env.version,
        });
        updates.keep_looking();
        let core = Self {
            inner: Arc::new(Inner {
                agents,
                transfer,
                updates,
                clock,
                engines: EnginesService::new(deps.store.clone(), packages),
                sessions,
                network,
                checks,
                places,
                routes,
                way_out,
                tools,
                subscriptions,
                extensions,
                store: deps.store,
                settings: deps.settings,
                profiles,
                env: Arc::new(deps.env),
                registry,
                shutdown: ShutdownSignal::default(),
                quit_op: AsyncMutex::new(None),
                events,
                cache: Mutex::new(RequestCache::new(CACHE_TTL, CACHE_CAPACITY)),
                cli_slots: Arc::new(Semaphore::new(CLI_IN_FLIGHT)),
                #[cfg(feature = "test-support")]
                hooks: deps.hooks,
                #[cfg(feature = "test-support")]
                calls: Mutex::new(std::collections::HashMap::new()),
            }),
        };
        tokio::spawn(keep_trash_tidy(Arc::downgrade(&core.inner)));
        tokio::spawn(keep_copies(Arc::downgrade(&core.inner)));
        let agents = core.inner.agents.clone();
        agents.serve(WeakCore(Arc::downgrade(&core.inner)));
        let settings = core.inner.settings.clone();
        tokio::spawn(async move { agents.follow(&settings.view().await.db).await });
        // What was on its way when the program ended the last time.
        core.bring_programs();
        core.tidy_ways();
        Ok(core)
    }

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

    /// How many times the handler of `name` ran (a cached repeat does not run it).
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

    #[allow(clippy::too_many_lines, reason = "one arm for each command")]
    async fn execute(&self, caller: &Caller, command: Command) -> Result<Reply, CommandError> {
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
        let store = &self.inner.store;
        let profiles = &self.inner.profiles;
        let engines = &self.inner.engines;
        let sessions = &self.inner.sessions;
        let routes = &self.inner.routes;
        let subscriptions = &self.inner.subscriptions;
        let extensions = &self.inner.extensions;
        let agents = &self.inner.agents;
        let closed = |ids: &[_]| {
            let closed = sessions.make_sure_closed(ids);
            closed.map_err(|e| command_error(&e))
        };
        let at = |id| sessions.pages(id, caller);
        let name = command.name();
        match command {
            Command::SystemStatus(_) => self.system_status().await,
            Command::SystemSnapshot(_) => self.system_snapshot().await,
            Command::SettingsGeneralGet(SettingsGeneralGet {}) => {
                done(&self.inner.settings.view().await)
            }
            Command::SettingsGeneralSet(request) => self.settings_set(request).await,
            Command::OperationGet(OperationGet { op_id }) => {
                match self.inner.registry.get(op_id).await {
                    Some(info) => done(&info),
                    None => Err(unknown_operation(op_id)),
                }
            }
            Command::OperationCancel(OperationCancel { op_id }) => {
                // A finished, expired or unknown operation is not an error for the one who
                // cancels: the wanted state is reached.
                self.inner.registry.cancel(op_id).await;
                done(&Ack {})
            }
            Command::SystemReport(_) => {
                let settings = self.inner.settings.view().await;
                let text = self.with_env(move |env| env.report(&settings)).await?;
                done(&SystemReportOutput { text })
            }
            Command::StorageUsage(_) => {
                let folders = self.with_env(AppEnv::storage_usage).await?;
                done(&StorageUsageOutput { folders })
            }
            Command::AppAutostartGet(_) => {
                let view = self.with_env(AppEnv::autostart).await?;
                done(&view.map_err(|e| command_error(&CoreError::from(e)))?)
            }
            Command::AppAutostartSet(AppAutostartSet { enabled }) => {
                let view = self.with_env(move |env| env.set_autostart(enabled)).await?;
                done(&view.map_err(|e| command_error(&CoreError::from(e)))?)
            }
            Command::AppQuit(_) => self.app_quit(caller).await,
            Command::BackupList(_) => {
                let copies = self.with_env(|env| hp_store::copies(&env.roots.data));
                done(&copies.await?)
            }
            Command::BackupMake(_) => {
                let data = &self.inner.env.roots.data;
                let made = store.back_up(data, CopyKind::Daily);
                answer(async { made.await.map(|()| Ack {}) }).await
            }
            Command::BackupRestore(request) => {
                if !self.is_idle() {
                    return Err(command_error(&CoreError::ProfileRunning));
                }
                let wanted =
                    self.with_env(move |env| hp_store::want_back(&env.roots.data, &request.name));
                wanted.await?.map_err(|e| command_error(&e))?;
                self.end_with(AfterQuit::Restart);
                done(&Ack {})
            }
            Command::UpdateStatus(_) => done(&self.inner.updates.state()),
            Command::UpdateCheck(_) => done(&Box::pin(self.inner.updates.check()).await),
            Command::UpdateInstall(_) => {
                let weak = || WeakCore(Arc::downgrade(&self.inner));
                let (looks, ends) = (weak(), weak());
                let is_free = move || looks.upgrade().is_none_or(|core| core.is_idle());
                self.inner.updates.install(is_free, move |after| {
                    if let Some(core) = ends.upgrade() {
                        core.end_with(after);
                    }
                });
                done(&Ack {})
            }
            Command::UpdateCancel(request) => {
                let cancelled = self.inner.updates.cancel(request.skip);
                let answered = answer(async { cancelled.await.map(|()| Ack {}) }).await?;
                let revision = self.inner.settings.view().await.revision;
                self.publish(CoreEvent::SettingsChanged { revision });
                Ok(answered)
            }
            Command::ProfileList(request) => {
                let states = sessions.list().into_iter();
                let states = states.map(|session| (session.profile_id, session.state.run_state()));
                answer(profiles.list(request, &states.collect())).await
            }
            Command::SessionList(_) => done(&sessions.list()),
            Command::ProfileLaunch(mut request) => {
                if matches!(caller, Caller::Mcp { .. }) {
                    request.launch_mode.get_or_insert(LaunchMode::Managed);
                }
                answer(sessions.launch(request)).await
            }
            Command::ProfileStop(request) => {
                sessions.stop(&request.profile_ids, request.force);
                done(&Ack {})
            }
            Command::TabList(request) => {
                paged(
                    at(request.profile_id),
                    |task| async move { task.tabs().await },
                )
                .await
            }
            Command::TabOpen(request) => {
                paged(at(request.profile_id), |task| async move {
                    task.open_tab(request).await
                })
                .await
            }
            Command::TabActivate(request) => {
                paged(at(request.profile_id), |task| async move {
                    task.activate_tab(request).await
                })
                .await
            }
            Command::TabClose(request) => {
                paged(at(request.profile_id), |task| async move {
                    task.close_tab(request).await
                })
                .await
            }
            Command::PageNavigate(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.navigate(request).await
                })
                .await
            }
            Command::PageGo(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.go(request).await
                })
                .await
            }
            Command::PageSnapshot(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.snapshot(request).await
                })
                .await
            }
            Command::PageText(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.text(request).await
                })
                .await
            }
            Command::PageScreenshot(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.picture(request).await
                })
                .await
            }
            Command::PageClick(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.click(request).await
                })
                .await
            }
            Command::PageType(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.write_text(request).await
                })
                .await
            }
            Command::PagePressKey(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.press(request).await
                })
                .await
            }
            Command::PageSelect(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.select(request).await
                })
                .await
            }
            Command::PageHover(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.hover(request).await
                })
                .await
            }
            Command::PageScroll(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.scroll(request).await
                })
                .await
            }
            Command::PageDrag(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.drag(request).await
                })
                .await
            }
            Command::PageWaitFor(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.wait_for(request).await
                })
                .await
            }
            Command::PageEvaluate(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.evaluate(request).await
                })
                .await
            }
            Command::DialogRespond(request) => {
                paged(at(request.place.profile_id), |task| async move {
                    task.respond(request).await
                })
                .await
            }
            Command::AgentList(_) => answer(agents.list()).await,
            Command::AgentCreate(request) => answer(agents.create(request)).await,
            Command::AgentUpdate(request) => answer(agents.update(request)).await,
            Command::AgentRenew(request) => answer(agents.renew(request.agent_id)).await,
            Command::AgentDelete(request) => {
                let deleted = agents.delete(request.agent_id);
                answer(async { deleted.await.map(|()| Ack {}) }).await
            }
            Command::AgentAnswer(request) => {
                let answered = agents.answer(request);
                answer(async { answered.await.map(|()| Ack {}) }).await
            }
            Command::AgentJournal(request) => answer(agents.journal(request)).await,
            Command::AgentJournalClear(_) => {
                answer(async { agents.clear_journal().await.map(|()| Ack {}) }).await
            }
            Command::ProfileHandOver(request) => {
                let over = |task: Task<_>| async move { task.hand_over(request.reason).await };
                paged(at(request.profile_id), over).await
            }
            Command::ProfileWaitForPerson(request) => {
                let patience = patience(request.timeout_s);
                let waits =
                    |task: Task<_>| async move { Ok(task.pages.until_given_back(patience).await) };
                paged(at(request.profile_id), waits).await
            }
            Command::ProfileTake(request) => {
                let taken = sessions.take_pages(request.profile_id, request.is_taken);
                done(&taken.map_err(|error| page_error(&error))?)
            }
            Command::ProfileGet(request) => answer(store.profiles().get(request.profile_id)).await,
            Command::ProfileDataSize(request) => {
                answer(profiles.data_size(request.profile_ids)).await
            }
            Command::GroupList(_) => answer(store.groups().list()).await,
            Command::StageList(_) => answer(store.stages().list()).await,
            Command::TagList(_) => answer(store.profiles().tags()).await,
            Command::ProfileCreate(request) => self.change(profiles.create(request)).await,
            Command::ProfileUpdate(request) => self.change(profiles.update(request)).await,
            Command::ProfileBulkUpdate(request) => {
                let before = async {
                    let profiles = store.profiles().bulk_update(request).await?;
                    Ok::<_, StoreError>(ProfilesOutput { profiles })
                };
                self.change(before).await
            }
            Command::ProfileRevert(request) => {
                let reverted = async {
                    store.profiles().revert(request.profiles).await?;
                    Ok::<_, StoreError>(Ack {})
                };
                self.change(reverted).await
            }
            Command::ProfileClone(request) => self.change(profiles.duplicate(request)).await,
            Command::ProfileTrash(request) => {
                closed(&request.profile_ids)?;
                self.change(profiles.trash(request.profile_ids)).await
            }
            Command::ProfileRestore(request) => {
                self.change(profiles.restore(request.profile_ids)).await
            }
            Command::ProfilePurge(request) => {
                self.change(profiles.purge(request.profile_ids)).await
            }
            Command::ProfileExport(request) => {
                let transfer = self.inner.transfer.clone();
                let export = async move |hears| transfer.export(request, hears).await;
                self.begin(name, caller, export).await
            }
            Command::ProfileImportLook(request) => {
                answer(Box::pin(self.inner.transfer.look(request))).await
            }
            Command::ProfileImport(request) => {
                let core = self.clone();
                let import = async move |hears| {
                    let done = core.inner.transfer.import(request, hears).await?;
                    core.publish(CoreEvent::RoutesChanged);
                    core.publish_profiles();
                    Ok(done)
                };
                self.begin(name, caller, import).await
            }
            Command::CookieList(request) => {
                answer(Box::pin(sessions.cookie_list(request, caller))).await
            }
            Command::CookieImport(request) => {
                answer(Box::pin(sessions.cookie_import(request, caller))).await
            }
            Command::CookieExport(request) => {
                answer(Box::pin(sessions.cookie_export(request, caller))).await
            }
            Command::CookieClear(request) => {
                answer(Box::pin(sessions.cookie_clear(request, caller))).await
            }
            Command::ExtensionList(_) => answer(extensions.list()).await,
            Command::ExtensionAdd(request) => answer(extensions.add(&request.source)).await,
            Command::ExtensionDelete(request) => {
                let deleted = extensions.delete(request.extension_ids);
                self.change(async { deleted.await.map(|()| Ack {}) }).await
            }
            Command::ExtensionCheckUpdates(_) => answer(extensions.check_updates()).await,
            Command::ExtensionAcceptUpdate(request) => {
                answer(extensions.accept_update(request.extension_id)).await
            }
            Command::ExtensionSetCreate(request) => answer(extensions.create_set(request)).await,
            Command::ExtensionSetUpdate(request) => answer(extensions.update_set(request)).await,
            Command::ExtensionSetDelete(request) => {
                let deleted = extensions.delete_set(request.set_id);
                self.change(async { deleted.await.map(|()| Ack {}) }).await
            }
            Command::ProfileExtensions(request) => self.change(extensions.choose(request)).await,
            Command::ProfileSeal(request) => {
                closed(&request.profile_ids)?;
                answer(async { sessions.seal(request).await.map(|()| Ack {}) }).await
            }
            Command::ProfilePassword(request) => {
                closed(&request.profile_ids)?;
                answer(async { sessions.change_password(request).await.map(|()| Ack {}) }).await
            }
            Command::ProfileUnseal(request) => {
                closed(&request.profile_ids)?;
                answer(async { sessions.unseal(request).await.map(|()| Ack {}) }).await
            }
            Command::ProfileUnlock(request) => {
                let opened = async {
                    let profiles = sessions.unlock(request).await?;
                    Ok::<_, CoreError>(ProfileUnlockOutput { profiles })
                };
                self.change(opened).await
            }
            Command::ProfileLock(request) => {
                let locked = sessions.lock(&request.profile_ids);
                self.change(async { locked.await.map(|()| Ack {}) }).await
            }
            Command::FingerprintGet(request) => {
                let id = request.profile_id;
                let shown = async {
                    // Before the result: a check that ends in between must not look lost.
                    let checking = self.inner.sessions.checking(id);
                    let output = profiles.fingerprint(id).await?;
                    Ok::<_, CoreError>(FingerprintOutput { checking, ..output })
                };
                answer(shown).await
            }
            Command::FingerprintCheck(request) => {
                let begun = self.inner.sessions.check_fingerprint(request.profile_id);
                answer(begun).await
            }
            Command::FingerprintRegenerate(request) => {
                closed(&request.profile_ids)?;
                self.change(profiles.regenerate(request.profile_ids)).await
            }
            Command::FingerprintRestore(request) => {
                closed(&[request.profile_id])?;
                self.change(profiles.restore_fingerprint(request)).await
            }
            Command::FingerprintUpdate(request) => {
                closed(&[request.profile_id])?;
                self.change(profiles.edit_fingerprint(request)).await
            }
            Command::RouteList(_) => {
                let (checks, places) = (&self.inner.checks, &self.inner.places);
                let programs = self.inner.tools.list().await;
                answer(routes.list(checks.running(), places.state(), programs)).await
            }
            Command::RouteCheck(request) => {
                self.inner.checks.begin(request.route_ids);
                done(&Ack {})
            }
            Command::RouteGet(request) => answer(store.routes().get(request.route_id)).await,
            Command::RouteLink(request) => answer(routes.link(request)).await,
            Command::RouteCreate(request) => {
                let created = self.change_routes(routes.create(request)).await;
                self.bring_programs();
                created
            }
            Command::RouteImport(request) => {
                let imported = self.change_routes(routes.import(request)).await;
                self.bring_programs();
                imported
            }
            Command::RouteUpdate(request) => {
                let id = request.route_id;
                let updated = async {
                    let card = routes.update(request).await?;
                    for route in routes.affected(id).await? {
                        self.inner.network.renew(route);
                    }
                    Ok::<_, CoreError>(card)
                };
                self.change_routes(updated).await
            }
            Command::RouteDelete(request) => {
                let deleted = async {
                    let used = self.inner.settings.view().await.db.network_app_route;
                    if used.is_some_and(|used| request.route_ids.contains(&used)) {
                        return Err(CoreError::ProgramGoesThrough);
                    }
                    routes.delete(request).await
                };
                let deleted = self.change_routes(counted(deleted)).await?;
                // Their profiles may go another way now.
                self.publish_profiles();
                Ok(deleted)
            }
            Command::RouteDistribute(request) => {
                let before = async {
                    if request.route_ids.is_empty() {
                        return Err(CoreError::Invalid {
                            field: "route_ids",
                            reason: "empty",
                        });
                    }
                    let rows = store.profiles();
                    let given = rows.assign_routes(request.profile_ids, request.route_ids);
                    Ok(ProfilesOutput {
                        profiles: given.await?,
                    })
                };
                self.change(before).await
            }
            Command::SubscriptionList(_) => answer(subscriptions.list()).await,
            Command::SubscriptionAdd(request) => {
                let added = self.change_routes(subscriptions.add(request)).await;
                self.bring_programs();
                added
            }
            Command::SubscriptionRefresh(request) => {
                subscriptions.refresh(request.subscription_ids);
                done(&Ack {})
            }
            Command::SubscriptionDelete(request) => {
                let deleted = subscriptions.delete(request.subscription_id);
                let deleted = async { deleted.await.map(|()| Ack {}) };
                self.change_routes(deleted).await
            }
            Command::VaultReset(_) => {
                let reset = async { routes.forget_passwords().await.map(|()| Ack {}) };
                self.change_routes(reset).await
            }
            Command::EngineList(_) => answer(engines.list()).await,
            Command::EngineInstall(EngineInstall { engine, version }) => {
                let begun = engines.packages.install(&engine, &version);
                answer(async { begun.map(|()| Ack {}).map_err(CoreError::from) }).await
            }
            Command::EnginePause(EnginePause { engine, version }) => {
                engines.packages.pause(&engine, &version);
                done(&Ack {})
            }
            Command::EngineCancel(EngineCancel { engine, version }) => {
                engines.packages.cancel(&engine, &version);
                done(&Ack {})
            }
            Command::EngineCheck(EngineCheck { engine, version }) => {
                let begun = engines.packages.check(&engine, &version);
                answer(async { begun.map(|()| Ack {}).map_err(CoreError::from) }).await
            }
            Command::EngineRemove(EngineRemove { engine, version }) => {
                let removed = engines.remove(engine, version);
                answer(async { removed.await.map(|()| Ack {}) }).await
            }
            Command::TrashEmpty(_) => self.change(profiles.empty_trash()).await,
            Command::GroupCreate(GroupCreate { name, color }) => {
                self.change(store.groups().create(name, color)).await
            }
            Command::GroupUpdate(request) => self.change(store.groups().update(request)).await,
            Command::GroupDelete(request) => {
                self.change(counted(store.groups().delete(request.group_id)))
                    .await
            }
            Command::StageCreate(StageCreate { name, color }) => {
                self.change(store.stages().create(name, color)).await
            }
            Command::StageUpdate(request) => self.change(store.stages().update(request)).await,
            Command::StageDelete(StageDelete {
                stage_id,
                move_to_stage_id,
            }) => {
                let stages = store.stages();
                self.change(counted(stages.delete(stage_id, move_to_stage_id)))
                    .await
            }
            Command::TagRename(TagRename { from, to }) => {
                let rows = store.profiles();
                self.change(counted(rows.replace_tag(from, Some(to)))).await
            }
            Command::TagDelete(request) => {
                let rows = store.profiles();
                self.change(counted(rows.replace_tag(request.tag, None)))
                    .await
            }
        }
    }

    /// Answers with the result of a change of profiles and tells everybody about it.
    async fn change<T, E>(
        &self,
        work: impl Future<Output = Result<T, E>>,
    ) -> Result<Reply, CommandError>
    where
        T: Serialize,
        E: HasErrorCode + Display,
    {
        let reply = answer(work).await?;
        self.publish_profiles();
        Ok(reply)
    }

    fn publish_profiles(&self) {
        self.publish(CoreEvent::ProfilesChanged {
            revision: self.inner.profiles.bump(),
        });
    }

    fn tidy_ways(&self) {
        let (store, network) = (self.inner.store.clone(), self.inner.network.clone());
        tokio::spawn(async move {
            if let Ok(cards) = store.routes().list().await {
                let routes = cards.iter().map(|card| card.id).collect();
                let tidied = tokio::task::spawn_blocking(move || network.tidy(&routes)).await;
                if let Err(error) = tidied {
                    tracing::warn!(%error, "the folders of Tor are not tidied");
                }
            }
        });
    }

    /// Brings what the saved ways need, in the background.
    fn bring_programs(&self) {
        let (store, tools) = (self.inner.store.clone(), self.inner.tools.clone());
        tokio::spawn(async move {
            match store.routes().list().await {
                Ok(cards) => tools.bring_for(&cards).await,
                Err(error) => tracing::warn!(%error, "nobody knows what the ways need"),
            }
        });
    }

    async fn change_routes<T, E>(
        &self,
        work: impl Future<Output = Result<T, E>>,
    ) -> Result<Reply, CommandError>
    where
        T: Serialize,
        E: HasErrorCode + Display,
    {
        let reply = answer(work).await?;
        self.publish(CoreEvent::RoutesChanged);
        Ok(reply)
    }

    /// Runs `work`, which touches the disk or the registry, on a blocking thread.
    async fn with_env<T: Send + 'static>(
        &self,
        work: impl FnOnce(&AppEnv) -> T + Send + 'static,
    ) -> Result<T, CommandError> {
        let env = Arc::clone(&self.inner.env);
        tokio::task::spawn_blocking(move || work(&env))
            .await
            .map_err(|e| command_error(&CoreError::from(e)))
    }

    /// Quitting is an operation with one step; it is not cancellable once started.
    /// Starts something long and answers with its number at once. The events and
    /// `operation_get` tell how far it is.
    async fn begin<T, W>(
        &self,
        name: CommandName,
        caller: &Caller,
        work: impl FnOnce(Hears) -> W,
    ) -> Result<Reply, CommandError>
    where
        T: Serialize + Send + 'static,
        W: Future<Output = Result<T, CoreError>> + Send + 'static,
    {
        let registry = self.inner.registry.clone();
        let started = registry.start(name.as_str(), caller).await;
        let (op_id, stop) = started.map_err(|e| command_error(&e))?;
        let (far, mut heard) = watch::channel((0, 0));
        let hears = move |done, whole| {
            far.send_replace((done, whole));
            !stop.is_cancelled()
        };
        let mut work = tokio::spawn(work(Arc::new(hears)));
        tokio::spawn(async move {
            let ended = loop {
                tokio::select! {
                    ended = &mut work => break ended,
                    Ok(()) = heard.changed() => {
                        let (done, total) = *heard.borrow_and_update();
                        registry.progress(moved(op_id, done, total)).await;
                    }
                }
            };
            let outcome = match ended.map_err(CoreError::from).flatten() {
                Err(CoreError::Transfer(TransferProblem::Stopped)) => OperationOutcome::Cancelled,
                Ok(output) => match serde_json::to_value(output) {
                    Ok(value) => OperationOutcome::Succeeded(value),
                    Err(error) => OperationOutcome::Failed(command_error(&CoreError::from(error))),
                },
                Err(error) => OperationOutcome::Failed(command_error(&error)),
            };
            registry.finish(op_id, outcome).await;
        });
        Ok(Reply::Started(OperationRef {
            op_id,
            already_running: false,
        }))
    }

    async fn app_quit(&self, caller: &Caller) -> Result<Reply, CommandError> {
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

    /// Whether no browser is open and nothing is done with the data of a profile.
    fn is_idle(&self) -> bool {
        let sessions = self.inner.sessions.list();
        !sessions.iter().any(|session| session.state.is_active())
    }

    /// Ends the program for something that has to come after it.
    fn end_with(&self, after: AfterQuit) {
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

    async fn system_status(&self) -> Result<Reply, CommandError> {
        done(&SystemStatusOutput {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            limits: self.inner.settings.view().await.file.limits,
            process_count: 0,
        })
    }

    async fn system_snapshot(&self) -> Result<Reply, CommandError> {
        done(&SystemSnapshotOutput {
            operations: self.inner.registry.list().await,
            settings_revision: self.inner.settings.view().await.revision,
        })
    }

    async fn settings_set(&self, request: SettingsGeneralSet) -> Result<Reply, CommandError> {
        let before = self.inner.settings.view().await;
        match self.inner.settings.set(request).await {
            Ok(view) => {
                if view.db.network_app_route != before.db.network_app_route {
                    self.inner.way_out.leave();
                }
                self.publish(CoreEvent::SettingsChanged {
                    revision: view.revision,
                });
                self.inner.agents.follow(&view.db).await;
                done(&view)
            }
            Err(e) => {
                // One half may have been saved before the other failed: subscribers still
                // have to learn about the change that happened.
                let after = self.inner.settings.view().await.revision;
                if after != before.revision {
                    self.publish(CoreEvent::SettingsChanged { revision: after });
                }
                Err(command_error(&e))
            }
        }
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
