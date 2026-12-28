//! Puts the services of the core together.

use std::sync::Arc;

use hp_domain::event::CoreEvent;
use hp_engines::{ENGINES, EngineIndex, GeoFiles, Packages};
use hp_platform::instance::{current_user_id, instance_id};
use hp_platform::process::Process;
use hp_store::Vault;
use tokio::sync::{Mutex as AsyncMutex, Semaphore, broadcast};

use super::upkeep::{keep_copies, keep_trash_tidy, leave_withdrawn};
use super::{Core, CoreDeps, Inner, ShutdownSignal};
use crate::agents::AgentsService;
use crate::app_env::AppEnv;
use crate::checks::ChecksService;
use crate::engines::EnginesService;
use crate::error::CoreError;
use crate::extensions::{ExtensionsService, Sources};
use crate::network::NetworkService;
use crate::operations::OperationRegistry;
use crate::places::Places;
use crate::profiles::{ProfileFolders, ProfilesService};
use crate::routes::RoutesService;
use crate::run_state::{SessionRecord, StateFile};
use crate::seal::{SealParts, SealService};
use crate::sessions::{Parts, SessionsService};
use crate::subscriptions::SubscriptionsService;
use crate::tools::ToolsService;
use crate::transfer::{TransferParts, TransferService};
use crate::updates::{UpdateParts, UpdatesService};
use crate::way_out::ProgramWay;

const EVENT_CAPACITY: usize = 4096;
/// Commands one CLI caller may have in flight (01 §4.3); the UI has no limit.
const CLI_IN_FLIGHT: usize = 8;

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

/// The base that tells in which country an address is.
fn geo_files(
    env: &AppEnv,
    source: &str,
    way_out: &ProgramWay,
    events: &broadcast::Sender<CoreEvent>,
) -> GeoFiles {
    let events = events.clone();
    GeoFiles::from_source(
        source,
        env.roots.data.join("geo"),
        env.roots.data.join("downloads"),
        Arc::new(way_out.clone()),
        move || {
            let _ = events.send(CoreEvent::RoutesChanged);
        },
    )
}

impl Core {
    /// Needs a running tokio runtime.
    pub fn start(deps: CoreDeps) -> Result<Self, CoreError> {
        tokio::runtime::Handle::try_current().map_err(|_| CoreError::NoRuntime)?;
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let registry = OperationRegistry::spawn(events.clone(), Arc::clone(&deps.clock))?;
        let folders = ProfileFolders::new(deps.env.roots.profiles.clone());
        let state = Arc::new(StateFile::open(&deps.env.roots.data));
        let instance = instance_id(&current_user_id()?, &deps.env.roots.data);
        let vault = Vault::new(deps.store.clone(), deps.keychain, &instance);
        let agents = AgentsService::new(
            deps.store.clone(),
            Arc::clone(&deps.clock),
            events.clone(),
            &deps.env,
            &instance,
        );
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
        let packages = bring(deps.index, ENGINES, CoreEvent::EnginesChanged);
        let engines = EnginesService::new(deps.store.clone(), packages.clone(), &deps.env);
        let profiles = ProfilesService::new(
            deps.store.clone(),
            Arc::clone(&deps.clock),
            folders.clone(),
            packages.clone(),
            deps.computer,
        );
        let tools = EngineIndex::parse(&deps.tools)?;
        let tools = ToolsService::new(bring(tools, "tools", CoreEvent::RoutesChanged));
        network.use_tools(tools.clone());
        let subscriptions = SubscriptionsService::new(
            deps.store.clone(),
            vault.clone(),
            Arc::new(way_out.clone()),
            Arc::clone(&deps.clock),
            events.clone(),
        );
        let extensions = ExtensionsService::new(
            deps.store.clone(),
            packages,
            Arc::new(way_out.clone()),
            Arc::clone(&deps.clock),
            events.clone(),
            Sources::new(deps.stores, &deps.catalogue)?,
            deps.env.roots.data.join("extensions"),
        );
        let places = Places::new(
            geo_files(&deps.env, &deps.geo_source, &way_out, &events),
            Arc::clone(&deps.clock),
        );
        let checks = ChecksService::new(
            deps.store.clone(),
            network.clone(),
            places.clone(),
            tools.clone(),
            Arc::clone(&deps.clock),
            events.clone(),
            deps.settings.clone(),
        );
        let still_open = state.still_open();
        let seals = SealService::new(SealParts {
            store: deps.store.clone(),
            vault: vault.clone(),
            folders: folders.clone(),
            clock: Arc::clone(&deps.clock),
            running: still_open.iter().map(|(it, _)| it.profile_id).collect(),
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
            engines: engines.clone(),
            extensions: extensions.clone(),
            network: network.clone(),
            state,
            events: events.clone(),
            are_unseen: deps.are_browsers_unseen,
        };
        let sessions = SessionsService::new(parts);
        let transfer = TransferService::new(TransferParts {
            store: deps.store.clone(),
            vault,
            clock: Arc::clone(&deps.clock),
            folders,
            engines: engines.clone(),
            extensions: extensions.clone(),
            seals,
            sessions: sessions.clone(),
        });
        let env = Arc::new(deps.env);
        let updates = UpdatesService::new(UpdateParts {
            store: deps.store.clone(),
            settings: deps.settings.clone(),
            way_out: Arc::new(way_out.clone()),
            clock: Arc::clone(&deps.clock),
            events: events.clone(),
            source: deps.updates,
            env: Arc::clone(&env),
        });
        let core = Self {
            inner: Arc::new(Inner {
                agents,
                transfer,
                updates,
                clock: deps.clock,
                engines,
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
                env,
                registry,
                shutdown: ShutdownSignal::default(),
                quit_op: AsyncMutex::new(None),
                events,
                cli_slots: Arc::new(Semaphore::new(CLI_IN_FLIGHT)),
                #[cfg(feature = "test-support")]
                hooks: deps.hooks,
            }),
        };
        core.look_after_itself(still_open);
        Ok(core)
    }

    fn sweep_traces(&self) {
        let roots = self.inner.env.roots.clone();
        tokio::task::spawn_blocking(move || {
            let engines = roots.components.join(hp_engines::ENGINES);
            if let Err(error) = hp_platform::traces::sweep(&engines, &roots.profiles) {
                tracing::warn!(%error, "traces of earlier versions stay until the next start");
            }
        });
    }

    /// What goes on by itself from the start to the end. `still_open`: the browsers that have
    /// outlived the program.
    fn look_after_itself(&self, still_open: Vec<(SessionRecord, Process)>) {
        self.inner.profiles.drop_leftovers();
        // One of an earlier version, still open, would only leave the same again.
        if still_open.is_empty() {
            self.sweep_traces();
        }
        // Browsers that are still open from the last time come before everything else.
        self.inner.sessions.find_again(still_open);
        let sessions = self.inner.sessions.clone();
        tokio::spawn(async move {
            // Before anybody else holds a profile: these two leave out one that is held.
            tokio::join!(sessions.erase_what_is_left(), sessions.seal_what_is_left());
            sessions.follow_browsers().await;
        });
        self.inner.subscriptions.keep_fresh(self.weak());
        self.inner.extensions.keep_fresh();
        self.inner.updates.keep_looking();
        tokio::spawn(keep_trash_tidy(Arc::downgrade(&self.inner)));
        tokio::spawn(keep_copies(Arc::downgrade(&self.inner)));
        let agents = self.inner.agents.clone();
        agents.serve(self.weak());
        let settings = self.inner.settings.clone();
        tokio::spawn(async move { agents.follow(&settings).await });
        tokio::spawn(leave_withdrawn(Arc::downgrade(&self.inner)));
        let tools = self.inner.tools.clone();
        tokio::spawn(async move { tools.drop_old().await });
        // What was on its way when the program ended the last time.
        self.bring_programs();
        self.tidy_ways();
    }
}
