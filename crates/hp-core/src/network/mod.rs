//! The network of open profiles (03 §2): a process for every route in use, a port of its own
//! for every profile, and what happens when a process falls over.
//!
//! A browser knows only its port. While nobody listens there it has no network at all, so
//! nothing here can make it go around its route.

mod link;
mod way;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use hp_domain::RouteId;
use hp_domain::event::CoreEvent;
use hp_domain::profile::EngineId;
use hp_domain::route::CheckReport;
use hp_domain::session::{LaunchProblem, NetworkState};
use hp_ipc::worker::{CheckDepth, Holder};
use hp_platform::process::Identity;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

use crate::app_env::AppEnv;
use crate::routes::RoutesService;
use crate::run_state::{EntranceRecord, StateFile};
use crate::tools::ToolsService;
use way::{Ask, Way};

/// Where network processes come from and where they write.
#[derive(Debug)]
struct Home {
    /// The program that becomes a network process.
    program: PathBuf,
    /// Keeps the channels of two copies of HiddenPool apart.
    instance: String,
    logs: PathBuf,
}

#[derive(Debug)]
struct Shared {
    home: Home,
    routes: RoutesService,
    state: Arc<StateFile>,
    events: broadcast::Sender<CoreEvent>,
    ways: Mutex<HashMap<RouteId, mpsc::UnboundedSender<Ask>>>,
    /// The programs of others that some ways need. They come through the network themselves,
    /// so they are told about a moment later.
    tools: OnceLock<ToolsService>,
    /// Ports that lead to a route, whether somebody listens there now or not.
    ports: Mutex<HashSet<u16>>,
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

/// What a profile sees of its entrance.
#[derive(Debug, Clone, Default)]
struct Door {
    state: NetworkState,
    /// The entrance is gone for good.
    lost: Option<LaunchProblem>,
}

impl NetworkService {
    pub fn new(
        env: &AppEnv,
        instance: String,
        routes: RoutesService,
        state: Arc<StateFile>,
        events: broadcast::Sender<CoreEvent>,
    ) -> Self {
        let home = Home {
            program: env.exe.clone(),
            instance,
            logs: env.roots.logs(),
        };
        let shared = Shared {
            home,
            routes,
            state,
            events,
            ways: Mutex::new(HashMap::new()),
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

    /// A port that leads to the route.
    pub async fn open(
        &self,
        route_id: RouteId,
        datagrams: bool,
    ) -> Result<Entrance, LaunchProblem> {
        let (reply, answer) = oneshot::channel();
        self.ask(route_id, Ask::Open { datagrams, reply });
        // The way is gone only when the program ends.
        answer.await.unwrap_or(Err(LaunchProblem::NoNetwork))
    }

    /// Everything about the route but its place.
    pub async fn check(
        &self,
        route_id: RouteId,
        depth: CheckDepth,
        now_ms: i64,
    ) -> Result<CheckReport, LaunchProblem> {
        let (reply, answer) = oneshot::channel();
        self.ask(
            route_id,
            Ask::Check {
                depth,
                now_ms,
                reply,
            },
        );
        answer.await.unwrap_or(Err(LaunchProblem::NoNetwork))
    }

    /// The port of a browser that has outlived the program.
    pub async fn find_again(
        &self,
        record: EntranceRecord,
        holder: &Identity,
    ) -> Result<Entrance, LaunchProblem> {
        let (reply, answer) = oneshot::channel();
        let holder = holder_of(holder);
        self.ask(
            record.route_id,
            Ask::FindAgain {
                record,
                holder,
                reply,
            },
        );
        answer.await.unwrap_or(Err(LaunchProblem::NoNetwork))
    }

    /// The route has changed: its process goes on with the old one only for the browsers that
    /// are open now.
    pub fn renew(&self, route_id: RouteId) {
        if let Some(way) = lock(&self.shared.ways).get(&route_id) {
            let _ = way.send(Ask::Renew);
        }
    }

    /// Ends the processes nobody needs. The others end after their browsers.
    pub async fn wind_up(&self) {
        let ways: Vec<_> = lock(&self.shared.ways).drain().collect();
        for (_, way) in ways {
            let (done, ended) = oneshot::channel();
            if way.send(Ask::WindUp { done }).is_ok() {
                let _ = ended.await;
            }
        }
    }

    /// Every port of this computer that belongs to a profile now.
    pub fn ports(&self) -> Vec<u16> {
        let mut ports: Vec<u16> = lock(&self.shared.ports).iter().copied().collect();
        ports.sort_unstable();
        ports
    }

    fn ask(&self, route_id: RouteId, ask: Ask) {
        let mut ways = lock(&self.shared.ways);
        let way = ways
            .entry(route_id)
            .or_insert_with(|| Way::start(Arc::clone(&self.shared), route_id));
        let _ = way.send(ask);
    }
}

impl Shared {
    /// The program at its place, for a way that needs one.
    async fn program(&self, program: Option<EngineId>) -> Result<Option<PathBuf>, LaunchProblem> {
        match (program, self.tools.get()) {
            (None, _) => Ok(None),
            (Some(program), Some(tools)) => tools.path(program).await.map(Some),
            (Some(_), None) => Err(LaunchProblem::Internal),
        }
    }

    fn tell(&self) {
        let _ = self.events.send(CoreEvent::SessionsChanged);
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

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}
