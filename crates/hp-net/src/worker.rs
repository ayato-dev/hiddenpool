//! The network process of one route (03 §2). It outlives a crash of the application together
//! with the browsers that go through it, and ends by itself when nobody needs it.

use std::collections::HashMap;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use futures::future::join_all;
use hp_domain::Secret;
use hp_domain::route::{DatagramCheck, FullWay, Hop, HopProblem, NetProblem};
use hp_ipc::server::{Notices, Service, parse_params, serve, to_value};
use hp_ipc::worker::{
    AttachHolder, CheckDepth, FoundKind, HEALTH, Hello, Holder, LARGEST_INIT,
    LISTENER_ATTACH_HOLDER, LISTENER_CLOSE, LISTENER_NOT_FOUND, LISTENER_OPEN, LISTENER_SHUT,
    ListenerClose, ListenerOpen, ListenerOpened, ListenerShut, ListenerState, Listeners, MAJOR,
    MINOR, NOT_READY, PORT_UNAVAILABLE, PROTO, ROUTE_CHECK, ROUTE_FAILED, ROUTE_START, RouteCheck,
    RouteStart, RouteStarted, SHUTDOWN, SITES_VISIT, STATE_DUMP, STATS_TICK, SitesVisit,
    UNAUTHORIZED, WorkerInit,
};
use hp_ipc::{RpcError, RpcRequest};
use hp_platform::net::listen_on_loopback;
use hp_platform::pipe::PipeServer;
use hp_platform::process::Process;
use hp_platform::sync::lock;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::time::{Instant, interval, sleep};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::check::{Depth, Services, check, follow, glance, visit};
use crate::here::Here;
use crate::port::listen_beside;
use crate::{
    Counts, Dialer, Entrance, Limits, Look, Opening, Route, Slips, Straight, System, Unexplored,
};

/// How often the application learns what has changed.
const TICK: Duration = Duration::from_secs(1);
/// Without the application: how long an entrance waits for its browser, and how long the
/// process waits for somebody to need it.
const PATIENCE: Duration = Duration::from_secs(30);
/// A port may be let go a little after the process that had it has ended.
const PORT_FREES_IN: Duration = Duration::from_secs(5);
const PORT_RETRY: Duration = Duration::from_millis(100);
const GOODBYE: Duration = Duration::from_secs(1);

/// Why a worker could not work, as its exit code (01 §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerExit {
    Done = 0,
    BadInit = 10,
    PipeTaken = 11,
}

/// Reads what the application says at the start. Ends with the input.
pub fn read_init(input: impl Read) -> io::Result<WorkerInit> {
    let mut bytes = Zeroizing::new(Vec::new());
    input.take(LARGEST_INIT).read_to_end(&mut bytes)?;
    let init: WorkerInit = serde_json::from_slice(&bytes)?;
    if init.major != MAJOR {
        return Err(io::Error::other("another version of the protocol"));
    }
    Ok(init)
}

/// Works until the application says goodbye or nobody needs the route any more.
pub async fn run(init: WorkerInit) -> WorkerExit {
    let straight = Arc::new(|is_filtered| Arc::new(Here::now(is_filtered)) as Arc<dyn Dialer>);
    run_with(init, straight, Services::default(), PATIENCE).await
}

/// Like [`run`], with another straight way, other services to ask in a check and another
/// patience.
pub async fn run_with(
    init: WorkerInit,
    straight: Straight,
    services: Services,
    patience: Duration,
) -> WorkerExit {
    let mut pipe = match PipeServer::bind(&init.pipe_name) {
        Ok(pipe) => pipe,
        Err(error) => {
            tracing::error!(%error, "the channel is taken");
            return WorkerExit::PipeTaken;
        }
    };
    let worker = Arc::new(Worker {
        id: init.worker_id,
        key: init.session_key,
        way: tokio::sync::Mutex::new(Some(init.way)),
        program: init.program,
        folder: init.folder,
        route: OnceLock::new(),
        straight,
        slips: init.is_filtered.then(Arc::default),
        services,
        patience,
        everywhere: Arc::new(Semaphore::new(Limits::CONNECTIONS_EVERYWHERE)),
        doors: Arc::default(),
        application: Mutex::new(None),
        done: CancellationToken::new(),
    });
    tokio::spawn(Arc::clone(&worker).look_after());
    let clients = TaskTracker::new();
    loop {
        let accepted = tokio::select! {
            () = worker.done.cancelled() => break,
            accepted = pipe.accept() => accepted,
        };
        match accepted {
            Ok(io) => {
                clients.spawn(serve(io, Arc::clone(&worker), clients.clone()));
            }
            Err(error) => {
                tracing::warn!(%error, "a client was not accepted");
                sleep(PORT_RETRY).await;
            }
        }
    }
    // The answer to the goodbye itself is still on its way.
    clients.close();
    let _ = tokio::time::timeout(GOODBYE, clients.wait()).await;
    WorkerExit::Done
}

struct Worker {
    id: Uuid,
    key: String,
    /// Until the route is started with it.
    way: tokio::sync::Mutex<Option<FullWay>>,
    program: Option<PathBuf>,
    folder: PathBuf,
    route: OnceLock<Arc<Route>>,
    straight: Straight,
    slips: Option<Arc<Slips>>,
    services: Services,
    patience: Duration,
    everywhere: Arc<Semaphore>,
    doors: Arc<Mutex<HashMap<Uuid, Door>>>,
    /// The application, while it is connected.
    application: Mutex<Option<Notices>>,
    done: CancellationToken,
}

struct Door {
    entrance: Entrance,
    holder: Option<Holder>,
    /// Since when nobody has come for it.
    waiting_since: Instant,
    /// What the application was told last.
    told: News,
}

/// What may change about an entrance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct News {
    counts: Counts,
    trouble: Option<HopProblem>,
    datagrams: bool,
}

impl Door {
    fn now(&self) -> News {
        News {
            counts: self.entrance.counts(),
            trouble: self.entrance.trouble(),
            datagrams: self.entrance.has_datagrams(),
        }
    }

    fn state(&self, listener_id: Uuid) -> ListenerState {
        let News {
            counts,
            trouble,
            datagrams,
        } = self.now();
        ListenerState {
            listener_id,
            port: self.entrance.port(),
            holder: self.holder,
            up_bytes: counts.up,
            down_bytes: counts.down,
            is_shut: self.entrance.is_shut(),
            datagrams,
            trouble,
        }
    }
}

impl Service for Worker {
    const LONGEST_FRAME: usize = hp_ipc::worker::LONGEST_FRAME;

    fn hello(&self, params: Value) -> Result<Value, RpcError> {
        let theirs: Hello = parse_params(params)?;
        if !theirs.is_compatible() {
            let code = RpcError::INCOMPATIBLE_VERSION;
            return Err(RpcError::new(
                code,
                format!("this is {PROTO} {MAJOR}.{MINOR}"),
            ));
        }
        // The system lets only this person in. The key keeps two copies of the program apart.
        if theirs.session_key != self.key {
            return Err(RpcError::new(UNAUTHORIZED, "the key does not fit"));
        }
        Ok(json!({ "major": MAJOR, "minor": MINOR, "worker_id": self.id }))
    }

    fn greeted(&self, client: &Notices) {
        *lock(&self.application) = Some(client.clone());
    }

    async fn handle(&self, request: RpcRequest) -> Result<Value, RpcError> {
        match request.method.as_str() {
            ROUTE_START => self.start(parse_params(request.params)?).await,
            ROUTE_CHECK => self.check(parse_params(request.params)?).await,
            SITES_VISIT => self.visit(parse_params(request.params)?).await,
            LISTENER_OPEN => self.open(parse_params(request.params)?).await,
            LISTENER_ATTACH_HOLDER => self.attach(parse_params(request.params)?),
            LISTENER_CLOSE => {
                let ListenerClose { listener_id } = parse_params(request.params)?;
                lock(&self.doors).remove(&listener_id);
                Ok(json!({}))
            }
            LISTENER_SHUT => {
                let ListenerShut {
                    listener_id,
                    is_shut,
                    approved,
                } = parse_params(request.params)?;
                let doors = lock(&self.doors);
                let door = doors.get(&listener_id).ok_or_else(no_entrance)?;
                if is_shut {
                    door.entrance.shut();
                } else {
                    door.entrance.open_again(approved);
                }
                Ok(json!({}))
            }
            STATE_DUMP => {
                let doors = lock(&self.doors);
                let listeners = doors.iter().map(|(id, door)| door.state(*id)).collect();
                to_value(&Listeners { listeners })
            }
            HEALTH => Ok(json!({})),
            SHUTDOWN => {
                lock(&self.doors).clear();
                self.done.cancel();
                Ok(json!({}))
            }
            other => {
                let code = RpcError::METHOD_NOT_FOUND;
                Err(RpcError::new(code, format!("unknown method {other}")))
            }
        }
    }
}

impl Worker {
    /// Learns what the proxies are. Asking again after a failure tries again.
    async fn start(&self, wanted: RouteStart) -> Result<Value, RpcError> {
        let avoid = &wanted.avoid_ports;
        let mut way = self.way.lock().await;
        let mut found = Vec::new();
        if let Some(waiting) = way.as_ref() {
            let dialer = Arc::new(System);
            let route = match waiting {
                FullWay::Proxies(hops) if hops.is_empty() => {
                    Route::straight(Arc::clone(&self.straight), self.slips.clone())
                }
                FullWay::Proxies(hops) => {
                    let copies = hops.iter().map(copy_of).collect();
                    let explored = Route::explore(copies, dialer).await;
                    let explored = explored.map_err(|error| failed(&error))?;
                    let kinds = explored.found.into_iter();
                    found = kinds.map(|(hop, kind)| FoundKind { hop, kind }).collect();
                    explored.route
                }
                FullWay::Tunnel(tunnel, keys) => {
                    let tunnel = Route::tunnel((**tunnel).clone(), keys, dialer).await;
                    tunnel.map_err(no_server)?
                }
                FullWay::Xray(server, keys) => {
                    let route = Route::xray(self.program()?, avoid, server, keys, dialer).await;
                    route.map_err(no_server)?
                }
                FullWay::Tor(tor, bridges) => {
                    let folder = &self.folder;
                    if let Err(error) = std::fs::create_dir_all(folder) {
                        tracing::error!(%error, "Tor has no folder");
                    }
                    let (program, bridges) = (self.program()?, bridges.expose());
                    let route = Route::tor(program, avoid, folder, tor, bridges, dialer).await;
                    route.map_err(no_server)?
                }
            };
            let _ = self.route.set(Arc::new(route));
            *way = None;
        }
        let inner_port = self.route.get().and_then(|route| route.inner_port());
        to_value(&RouteStarted { found, inner_port })
    }

    fn program(&self) -> Result<&Path, RpcError> {
        let program = self.program.as_deref();
        program.ok_or_else(|| no_server(NetProblem::ProgramMissing))
    }

    fn route(&self) -> Result<Arc<Route>, RpcError> {
        let route = self.route.get().map(Arc::clone);
        route.ok_or_else(|| RpcError::new(NOT_READY, "the route is not started"))
    }

    /// Looks which of these sites open, also past the filters of the provider.
    async fn visit(&self, wanted: SitesVisit) -> Result<Value, RpcError> {
        let route = self.route()?.past_filters();
        let visits = wanted.sites.iter().map(|site| visit(&route, site));
        to_value(&join_all(visits).await)
    }

    async fn check(&self, wanted: RouteCheck) -> Result<Value, RpcError> {
        // An open entrance is asked itself: another way like it may come out elsewhere.
        let look = lock(&self.doors)
            .get(&wanted.listener_id)
            .map(|door| door.entrance.look());
        let route = match &look {
            Some(look) => Arc::clone(look.route()),
            None => self.route()?.apart(wanted.listener_id),
        };
        // One press changes the server of a program beside us, and past the next one datagrams may
        // go straight out. So even a glance has to follow them there.
        let is_enough = wanted.depth == CheckDepth::Glance && !route.is_near();
        let has_datagrams = !is_enough && look.as_ref().is_some_and(Look::has_datagrams);
        let (probes, now) = (self.services.of(&route), wanted.now_ms);
        let mut report = match wanted.depth {
            CheckDepth::Glance => glance(&route, probes, has_datagrams, now).await,
            CheckDepth::Launch => check(&route, probes, Depth::LAUNCH, now).await,
            CheckDepth::Full => check(&route, probes, Depth::FULL, now).await,
        };
        if let Some(look) = look {
            if has_datagrams && report.works() {
                // They end for good, and one silence may be a hiccup.
                if report.datagrams == DatagramCheck::No {
                    report.datagrams = follow(&route, probes, &report.exit).await;
                }
                if !report.carries_datagrams() {
                    look.ends_datagrams();
                }
            }
            look.done();
        }
        to_value(&report)
    }

    async fn open(&self, wanted: ListenerOpen) -> Result<Value, RpcError> {
        let taken = |error: io::Error| RpcError::new(PORT_UNAVAILABLE, error.to_string());
        let listener = bind(wanted.port, &wanted.avoid_ports)
            .await
            .map_err(taken)?;
        let limits = Limits::new(Arc::clone(&self.everywhere));
        let mut route = self.route()?.apart(wanted.listener_id);
        if !wanted.ipv6 {
            route = route.without_ipv6();
        }
        let opening = Opening {
            datagrams: wanted.datagrams,
            is_shut: wanted.is_shut,
            approved: wanted.approved,
        };
        let probes = self.services.of(&route);
        let entrance = Entrance::open(listener, route, opening, probes, limits);
        let entrance = entrance.map_err(taken)?;
        let port = entrance.port();
        let door = Door {
            entrance,
            holder: None,
            waiting_since: Instant::now(),
            // It knows what it has asked for.
            told: News {
                datagrams: wanted.datagrams,
                ..News::default()
            },
        };
        lock(&self.doors).insert(wanted.listener_id, door);
        to_value(&ListenerOpened { port })
    }

    /// From now on the entrance closes together with the browser.
    fn attach(&self, wanted: AttachHolder) -> Result<Value, RpcError> {
        let AttachHolder {
            listener_id,
            holder,
        } = wanted;
        {
            let mut doors = lock(&self.doors);
            let door = doors.get_mut(&listener_id);
            let door = door.ok_or_else(no_entrance)?;
            door.holder = Some(holder);
        }
        let process = Process::open(holder.pid)
            .filter(|process| process.identity().created == holder.created);
        let doors = Arc::clone(&self.doors);
        tokio::spawn(async move {
            if let Some(process) = process
                && let Err(error) = process.exited().await
            {
                tracing::error!(%error, "cannot wait for the end of a browser");
            }
            let mut doors = lock(&doors);
            if doors
                .get(&listener_id)
                .is_some_and(|door| door.holder == Some(holder))
            {
                doors.remove(&listener_id);
            }
        });
        Ok(json!({}))
    }

    /// Tells the application what has changed. Without it, ends what nobody needs.
    async fn look_after(self: Arc<Self>) {
        let mut ticks = interval(TICK);
        // When the application, and when anybody at all, was last here.
        let (mut alone_since, mut idle_since) = (Instant::now(), Instant::now());
        while !self.done.is_cancelled() {
            ticks.tick().await;
            let application = lock(&self.application)
                .clone()
                .filter(|client| !client.is_gone());
            if self.route.get().is_some_and(|route| route.has_fallen()) {
                // The next process begins anew on the same ports.
                tracing::error!("the way has fallen over");
                self.done.cancel();
            }
            let mut doors = lock(&self.doors);
            if let Some(application) = application {
                (alone_since, idle_since) = (Instant::now(), Instant::now());
                let changed = doors.iter_mut().filter_map(|(id, door)| {
                    let now = door.now();
                    let changed = std::mem::replace(&mut door.told, now) != now;
                    changed.then(|| door.state(*id))
                });
                let listeners: Vec<_> = changed.collect();
                if !listeners.is_empty() {
                    let news = serde_json::to_value(Listeners { listeners });
                    application.tell(STATS_TICK, news.unwrap_or_default());
                }
                continue;
            }
            doors.retain(|_, door| {
                let waited_for = door.waiting_since.max(alone_since).elapsed();
                door.holder.is_some() || waited_for < self.patience
            });
            if doors.values().any(|door| door.holder.is_some()) {
                idle_since = Instant::now();
            } else if idle_since.elapsed() >= self.patience {
                tracing::info!("nobody needs this route any more");
                self.done.cancel();
            }
        }
    }
}

fn no_entrance() -> RpcError {
    RpcError::new(LISTENER_NOT_FOUND, "no such entrance")
}

fn no_server(problem: NetProblem) -> RpcError {
    failed(&Unexplored::Problem(HopProblem { hop: 0, problem }))
}

fn failed(error: &Unexplored) -> RpcError {
    let mut failed = RpcError::new(ROUTE_FAILED, error.to_string());
    if let Unexplored::Problem(problem) = error {
        failed.data = serde_json::to_value(problem).ok();
    }
    failed
}

fn copy_of(hop: &Hop) -> Hop {
    Hop {
        proxy: hop.proxy.clone(),
        password: Secret::new(hop.password.expose().clone()),
    }
}

/// Exactly `port`, or any that is not in `avoid` for 0.
async fn bind(port: u16, avoid: &[u16]) -> io::Result<std::net::TcpListener> {
    if port != 0 {
        let deadline = Instant::now() + PORT_FREES_IN;
        loop {
            match listen_on_loopback(port) {
                Err(_) if Instant::now() < deadline => sleep(PORT_RETRY).await,
                bound => return bound,
            }
        }
    }
    listen_beside(avoid)
}
