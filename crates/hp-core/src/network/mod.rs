//! The network of open profiles (03 §2): a process for every route in use, a port of its own
//! for every profile, and what happens when a process falls over.
//!
//! A browser knows only its port. While nobody listens there it has no network at all, so
//! nothing here can make it go around its route.

mod link;
mod way;

use std::collections::{HashMap, HashSet};
use std::fs::DirEntry;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use hp_domain::RouteId;
use hp_domain::event::CoreEvent;
use hp_domain::host::Host;
use hp_domain::profile::EngineId;
use hp_domain::route::{CheckReport, HopProblem, NetProblem, Proxy, SiteAnswer};
use hp_domain::session::{LaunchProblem, NetworkState};
use hp_ipc::worker::{Holder, RouteCheck, SitesVisit};
use hp_platform::files::remove;
use hp_platform::process::Identity;
use hp_platform::sync::lock;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::timeout;
use uuid::Uuid;

use crate::app_env::AppEnv;
use crate::error::CoreError;
use crate::events::Events;
use crate::routes::RoutesService;
use crate::run_state::{EntranceRecord, StateFile, WorkerRecord};
use crate::settings::SettingsService;
use crate::tools::ToolsService;
use way::{Ask, Way};

const WINDS_UP_IN: Duration = Duration::from_secs(3);

/// Where network processes come from and where they write.
#[derive(Debug)]
struct Home {
    /// The program that becomes a network process.
    program: PathBuf,
    /// Keeps the channels of two copies of HiddenPool apart.
    instance: String,
    /// `<route>.2026-12-27.log`.
    logs: PathBuf,
    /// What Tor knows of its network, a folder for each route.
    tor: PathBuf,
}

#[derive(Debug)]
struct Shared {
    home: Home,
    routes: RoutesService,
    settings: SettingsService,
    state: Arc<StateFile>,
    events: Events,
    ways: Mutex<Ways>,
    /// The programs of others that some ways need. They come through the network themselves,
    /// so they are told about a moment later.
    tools: OnceLock<ToolsService>,
    /// Ports that lead to a route, whether somebody listens there now or not.
    ports: Mutex<HashSet<u16>>,
}

#[derive(Debug, Default)]
struct Ways {
    /// The ways new profiles take. One that has been changed since is not here any more, and
    /// goes on by itself for the browsers that are open on it.
    current: HashMap<RouteId, Current>,
    /// Such changed ones from before a crash. Their browsers come back to them one by one.
    found: HashMap<Uuid, mpsc::WeakUnboundedSender<Ask>>,
}

#[derive(Debug)]
struct Current {
    id: Uuid,
    asks: mpsc::UnboundedSender<Ask>,
    /// For the straight way: the proxy of the system it has begun with.
    system_proxy: Option<Proxy>,
}

/// A cheap handle; clones share one state.
#[derive(Debug, Clone)]
pub(crate) struct NetworkService {
    shared: Arc<Shared>,
}

/// The port of one open profile. It leads to its route until this value is dropped.
#[derive(Debug)]
pub(crate) struct Entrance {
    pub record: EntranceRecord,
    state: watch::Receiver<Door>,
    way: mpsc::UnboundedSender<Ask>,
}

/// What may go through an entrance.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Passage {
    /// Whether datagrams come back this way.
    pub datagrams: bool,
    /// Whether pages may go to sites by IPv6, where that is for us to say.
    pub ipv6: bool,
    /// Where the way is known to come out.
    pub approved: Option<IpAddr>,
}

/// What a profile sees of its entrance.
#[derive(Debug, Clone, Default)]
struct Door {
    state: NetworkState,
    /// It is shut until somebody has looked where it leads out now.
    is_unsure: bool,
    /// The entrance is gone for good.
    lost: Option<LaunchProblem>,
}

impl NetworkService {
    pub fn new(
        env: &AppEnv,
        instance: String,
        routes: RoutesService,
        settings: SettingsService,
        state: Arc<StateFile>,
        events: Events,
    ) -> Self {
        let home = Home {
            program: env.exe.clone(),
            instance,
            logs: env.roots.worker_logs(),
            tor: env.roots.data.join("tor"),
        };
        let shared = Shared {
            home,
            routes,
            settings,
            state,
            events,
            ways: Mutex::default(),
            tools: OnceLock::new(),
            ports: Mutex::new(HashSet::new()),
        };
        Self {
            shared: Arc::new(shared),
        }
    }

    /// To be called once, before the first way that needs a program.
    pub fn use_tools(&self, tools: ToolsService) {
        let _ = self.shared.tools.set(tools);
    }

    /// See [`RoutesService::system_proxy`].
    pub fn system_proxy(&self) -> Option<Proxy> {
        self.shared.routes.system_proxy()
    }

    /// Deletes what Tor remembers for routes that are not there any more, and their logs. Works
    /// with the disk.
    pub fn tidy(&self, routes: &HashSet<RouteId>) {
        let home = &self.shared.home;
        let is_left = |entry: &DirEntry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let route = name.split('.').next().unwrap_or_default().parse();
            route.is_ok_and(|route: RouteId| !routes.contains(&route))
        };
        let folders = [&home.tor, &home.logs].into_iter();
        let entries = folders.filter_map(|folder| std::fs::read_dir(folder).ok());
        for entry in entries.flatten().flatten().filter(is_left) {
            if let Err(error) = remove(&entry.path()) {
                tracing::warn!(%error, "something of a deleted route stays on the disk");
            }
        }
    }

    /// A port that leads to the route.
    pub async fn open(
        &self,
        route_id: RouteId,
        listener_id: Uuid,
        passage: Passage,
    ) -> Result<Entrance, LaunchProblem> {
        let (reply, answer) = oneshot::channel();
        let open = Ask::Open {
            listener_id,
            passage,
            reply,
        };
        self.ask(route_id, open);
        // The way is gone only when the program ends.
        answer.await.unwrap_or(Err(LaunchProblem::NoNetwork))
    }

    /// Which of these sites open without a proxy, also past the filters of the provider.
    pub async fn visit(&self, sites: Vec<Host>) -> Result<Vec<SiteAnswer>, CoreError> {
        let (reply, answer) = oneshot::channel();
        let wanted = SitesVisit { sites };
        self.ask(RouteId::DIRECT, Ask::Visit { wanted, reply });
        answer.await.map_err(|_| CoreError::NoNetwork)
    }

    /// Everything about the route but its place, and the id of the way that was checked.
    pub async fn check(
        &self,
        route_id: RouteId,
        wanted: RouteCheck,
    ) -> (Uuid, Result<CheckReport, LaunchProblem>) {
        let (reply, answer) = oneshot::channel();
        let way_id = self.ask(route_id, Ask::Check { wanted, reply });
        let checked = answer.await.unwrap_or(Err(LaunchProblem::NoNetwork));
        (way_id, checked)
    }

    /// The port of a browser that has outlived the program.
    pub async fn find_again(
        &self,
        record: EntranceRecord,
        holder: &Identity,
    ) -> Result<Entrance, LaunchProblem> {
        let (reply, answer) = oneshot::channel();
        let ask = Ask::FindAgain {
            record,
            holder: holder_of(holder),
            reply,
        };
        let known = {
            let state = self.shared.state.state();
            let mut workers = state.workers.iter();
            workers
                .find(|worker| worker.way_id == record.way_id)
                .cloned()
        };
        let system_proxy = self.system_proxy_for(record.route_id);
        let is_changed =
            |known: &WorkerRecord| !known.suits(record.route_id, system_proxy.as_ref());
        // It stays for as long as somebody may ask it.
        let _changed = if let Some(known) = known.filter(is_changed) {
            let way = self.changed_way(known);
            let _ = way.send(ask);
            Some(way)
        } else {
            self.ask(record.route_id, ask);
            None
        };
        answer.await.unwrap_or(Err(LaunchProblem::NoNetwork))
    }

    /// The way of a process from before a crash that new profiles do not take any more.
    fn changed_way(&self, known: WorkerRecord) -> mpsc::UnboundedSender<Ask> {
        let mut ways = lock(&self.shared.ways);
        let way_id = known.way_id;
        let found = ways.found.get(&way_id);
        if let Some(way) = found.and_then(mpsc::WeakUnboundedSender::upgrade) {
            return way;
        }
        // Should the computer be as it was once more, it stays an old one.
        self.shared.state.change(|state| {
            let mut workers = state.workers.iter_mut();
            if let Some(worker) = workers.find(|worker| worker.way_id == way_id) {
                worker.is_old = true;
            }
        });
        let known = WorkerRecord {
            is_old: true,
            ..known
        };
        let way = Way::go_on(Arc::clone(&self.shared), known);
        ways.found.insert(way_id, way.downgrade());
        way
    }

    /// The route has changed: its process goes on with the old one only for the browsers that
    /// are open now.
    pub fn renew(&self, route_id: RouteId) {
        self.retire(&mut lock(&self.shared.ways), route_id);
    }

    fn retire(&self, ways: &mut Ways, route_id: RouteId) {
        let state = &self.shared.state;
        let is_new = |worker: &WorkerRecord| worker.route_id == route_id && !worker.is_old;
        if state.state().workers.iter().any(is_new) {
            // The next process of this route must not be taken for this one.
            state.change(|state| {
                let of_route = state.workers.iter_mut().filter(|worker| is_new(worker));
                of_route.for_each(|worker| worker.is_old = true);
            });
        }
        if let Some(way) = ways.current.remove(&route_id) {
            let _ = way.asks.send(Ask::Renew);
        }
    }

    /// Whether new profiles would go this way.
    pub fn is_current(&self, route_id: RouteId, way_id: Uuid) -> bool {
        let ways = lock(&self.shared.ways);
        let current = ways.current.get(&route_id);
        current.is_some_and(|way| way.id == way_id)
    }

    /// Ends the processes nobody needs. The others end after their browsers.
    pub async fn wind_up(&self) {
        let ways = std::mem::take(&mut lock(&self.shared.ways).current);
        for way in ways.into_values() {
            let (done, ended) = oneshot::channel();
            if way.asks.send(Ask::WindUp { done }).is_ok() {
                // One that is still looking for its server ends by itself a little later.
                let _ = timeout(WINDS_UP_IN, ended).await;
            }
        }
    }

    /// Every port of this computer that belongs to a profile now.
    pub fn ports(&self) -> Vec<u16> {
        let mut ports: Vec<u16> = lock(&self.shared.ports).iter().copied().collect();
        ports.sort_unstable();
        ports
    }

    /// Answers with the id of the way that was asked.
    fn ask(&self, route_id: RouteId, ask: Ask) -> Uuid {
        let system_proxy = self.system_proxy_for(route_id);
        let mut ways = lock(&self.shared.ways);
        let current = ways.current.get(&route_id);
        // A VPN program has been started or ended since. Whoever opens now goes with it.
        if current.is_some_and(|way| way.system_proxy != system_proxy) {
            self.retire(&mut ways, route_id);
        }
        let way = ways.current.entry(route_id).or_insert_with(|| {
            let known = {
                let state = self.shared.state.state();
                let mut workers = state.workers.iter();
                workers
                    .find(|worker| worker.suits(route_id, system_proxy.as_ref()))
                    .cloned()
            };
            let shared = Arc::clone(&self.shared);
            let (id, asks) = match known {
                Some(known) => (known.way_id, Way::go_on(shared, known)),
                None => Way::start(shared, route_id),
            };
            Current {
                id,
                asks,
                system_proxy,
            }
        });
        let _ = way.asks.send(ask);
        way.id
    }

    fn system_proxy_for(&self, route_id: RouteId) -> Option<Proxy> {
        let is_straight = route_id == RouteId::DIRECT;
        is_straight.then(|| self.system_proxy()).flatten()
    }
}

impl Shared {
    /// Whether a new process of the route goes past the filters of the provider.
    async fn is_filtered(&self, route_id: RouteId) -> bool {
        route_id == RouteId::DIRECT && self.settings.view().await.db.network_past_filters
    }

    /// The program at its place, for a way that needs one.
    async fn program(&self, program: Option<EngineId>) -> Result<Option<PathBuf>, LaunchProblem> {
        match (program, self.tools.get()) {
            (None, _) => Ok(None),
            (Some(program), Some(tools)) => tools.path(program).await.map(Some),
            (Some(_), None) => Err(LaunchProblem::Internal),
        }
    }

    fn tell(&self) {
        self.events.tell(CoreEvent::SessionsChanged);
    }
}

impl Entrance {
    /// The entrance now belongs to the browser and closes together with it, even without us.
    pub fn hold(&self, browser: &Identity) {
        let _ = self.way.send(Ask::Hold {
            listener_id: self.record.listener_id,
            holder: holder_of(browser),
        });
    }

    /// Shows how the entrance is doing to whoever asks.
    pub fn watch(&self) -> Watch {
        Watch(self.state.clone())
    }

    /// Everything about the way this very entrance leads out by, but its place.
    pub async fn check(&self, wanted: RouteCheck) -> Result<CheckReport, LaunchProblem> {
        let (reply, answer) = oneshot::channel();
        let _ = self.way.send(Ask::Check { wanted, reply });
        answer.await.unwrap_or(Err(LaunchProblem::NoNetwork))
    }

    /// Waits until something is wrong with the proxy, this computer goes online from elsewhere,
    /// or the way has begun anew.
    pub async fn is_in_trouble(&self) {
        let is_so = |door: &Door| door.is_unsure || door.state.trouble.is_some();
        if self.state.clone().wait_for(is_so).await.is_err() {
            // The way is gone, and whoever follows the browser hears of it.
            std::future::pending::<()>().await;
        }
    }

    /// It is shut because its process has begun anew.
    pub fn is_unsure(&self) -> bool {
        self.state.borrow().is_unsure
    }

    /// Bytes both ways until now.
    pub fn traffic(&self) -> u64 {
        let door = self.state.borrow();
        door.state.up + door.state.down
    }

    /// From now on nothing goes out, and whatever is open ends.
    pub async fn shut(&self) {
        self.set_shut(true, None).await;
    }

    /// Lets the pages out again. `approved`: where the way comes out, unless that is another
    /// address every time.
    pub async fn open_again(&self, approved: Option<IpAddr>) {
        self.set_shut(false, approved).await;
    }

    /// What the entrance has noticed about the proxy.
    pub fn trouble(&self) -> Option<HopProblem> {
        self.state.borrow().state.trouble
    }

    /// Without a proxy pages go out from the address this computer had at the start, and from no
    /// other. This one is gone.
    pub fn has_moved(&self) -> bool {
        let trouble = self.trouble();
        trouble.is_some_and(|trouble| trouble.problem == NetProblem::Moved)
    }

    /// From now on the way goes from where this computer is now. It is shut until somebody has
    /// looked.
    pub async fn begin_anew(&self) {
        let (done, is_done) = oneshot::channel();
        let _ = self.way.send(Ask::Reopen {
            listener_id: self.record.listener_id,
            done,
        });
        let _ = is_done.await;
    }

    async fn set_shut(&self, is_shut: bool, approved: Option<IpAddr>) {
        let (done, is_done) = oneshot::channel();
        let _ = self.way.send(Ask::Shut {
            listener_id: self.record.listener_id,
            is_shut,
            approved,
            done,
        });
        let _ = is_done.await;
    }

    /// Waits until the entrance is gone for good. The browser must not go on then: the port
    /// may be given to somebody else.
    pub async fn lost(&self) -> LaunchProblem {
        let mut state = self.state.clone();
        let gone = state.wait_for(|door| door.lost.is_some()).await;
        let problem = gone.ok().and_then(|door| door.lost.clone());
        problem.unwrap_or(LaunchProblem::NetworkLost)
    }
}

impl Drop for Entrance {
    fn drop(&mut self) {
        let _ = self.way.send(Ask::Close {
            listener_id: self.record.listener_id,
            port: self.record.port,
        });
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Watch(watch::Receiver<Door>);

impl Watch {
    pub fn state(&self) -> NetworkState {
        self.0.borrow().state.clone()
    }
}

fn holder_of(process: &Identity) -> Holder {
    Holder {
        pid: process.pid,
        created: process.created,
    }
}
