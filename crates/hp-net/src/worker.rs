//! The network process of one route (03 §2). It outlives a crash of the application together
//! with the browsers that go through it, and ends by itself when nobody needs it.

use std::collections::HashMap;
use std::io::{self, Read};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hp_domain::route::HopProblem;
use hp_ipc::server::{Notices, Service, parse_params, serve, to_value};
use hp_ipc::worker::{
    AttachHolder, HEALTH, Hello, Holder, LARGEST_INIT, LISTENER_ATTACH_HOLDER, LISTENER_CLOSE,
    LISTENER_NOT_FOUND, LISTENER_OPEN, ListenerClose, ListenerOpen, ListenerOpened, ListenerState,
    Listeners, MAJOR, MINOR, PORT_UNAVAILABLE, PROTO, SHUTDOWN, STATE_DUMP, STATS_TICK,
    UNAUTHORIZED, WorkerInit,
};
use hp_ipc::{RpcError, RpcRequest};
use hp_platform::net::listen_on_loopback;
use hp_platform::pipe::PipeServer;
use hp_platform::process::Process;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::time::{Instant, interval, sleep};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{Counts, Entrance, Limits, Route, System};

/// How often the application learns what has changed.
const TICK: Duration = Duration::from_secs(1);
/// Without the application: how long an entrance waits for its browser, and how long the
/// process waits for somebody to need it.
const PATIENCE: Duration = Duration::from_secs(30);
/// A port may be let go a little after the process that had it has ended.
const PORT_FREES_IN: Duration = Duration::from_secs(5);
const PORT_RETRY: Duration = Duration::from_millis(100);
/// The system may give out a port that belongs to a browser whose entrance is down.
const OTHER_PORT_TRIES: usize = 16;
const GOODBYE: Duration = Duration::from_secs(1);

/// Why a worker could not work, as its exit code (01 §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerExit {
    Done = 0,
    BadInit = 10,
    PipeTaken = 11,
    ImpossibleRoute = 20,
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
    let dialer = Arc::new(System);
    let route = if init.hops.is_empty() {
        Route::direct(dialer)
    } else {
        match Route::through(init.hops, dialer) {
            Ok(route) => route,
            Err(error) => {
                tracing::error!(%error, "this route cannot work");
                return WorkerExit::ImpossibleRoute;
            }
        }
    };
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
        route: Arc::new(route),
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
    route: Arc<Route>,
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
    told: (Counts, Option<HopProblem>),
}

impl Door {
    fn now(&self) -> (Counts, Option<HopProblem>) {
        (self.entrance.counts(), self.entrance.trouble())
    }

    fn state(&self, listener_id: Uuid) -> ListenerState {
        let (counts, trouble) = self.now();
        ListenerState {
            listener_id,
            port: self.entrance.port(),
            holder: self.holder,
            up_bytes: counts.up,
            down_bytes: counts.down,
            active_conns: counts.connections,
            udp_assocs: counts.associations,
            rejected: counts.turned_away,
            trouble,
        }
    }
}

impl Service for Worker {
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
            LISTENER_OPEN => self.open(parse_params(request.params)?).await,
            LISTENER_ATTACH_HOLDER => self.attach(parse_params(request.params)?),
            LISTENER_CLOSE => {
                let ListenerClose { listener_id } = parse_params(request.params)?;
                lock(&self.doors).remove(&listener_id);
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
    async fn open(&self, wanted: ListenerOpen) -> Result<Value, RpcError> {
        let taken = |error: io::Error| RpcError::new(PORT_UNAVAILABLE, error.to_string());
        let listener = bind(wanted.port, &wanted.avoid_ports)
            .await
            .map_err(taken)?;
        let limits = Limits::new(Arc::clone(&self.everywhere));
        let route = Arc::clone(&self.route);
        let entrance = Entrance::open(listener, route, wanted.datagrams, limits).map_err(taken)?;
        let port = entrance.port();
        let door = Door {
            entrance,
            holder: None,
            waiting_since: Instant::now(),
            told: <_>::default(),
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
            let door = door.ok_or_else(|| RpcError::new(LISTENER_NOT_FOUND, "no such entrance"))?;
            door.holder = Some(holder);
        }
        let process = Process::open(holder.pid)
            .filter(|process| process.identity().created == holder.created);
        let doors = Arc::clone(&self.doors);
        tokio::spawn(async move {
            if let Some(process) = process
                && let Err(error) = process.exited().await
            {
                // The application closes the entrance itself while it runs.
                tracing::error!(%error, "cannot follow a browser");
                return;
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
                door.holder.is_some() || waited_for < PATIENCE
            });
            if !doors.is_empty() {
                idle_since = Instant::now();
            } else if idle_since.elapsed() >= PATIENCE {
                tracing::info!("nobody needs this route any more");
                self.done.cancel();
            }
        }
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
    // Refused ports stay taken until the end, or the system would give the same one again.
    let mut refused = Vec::new();
    for _ in 0..OTHER_PORT_TRIES {
        let listener = listen_on_loopback(0)?;
        if !avoid.contains(&listener.local_addr()?.port()) {
            return Ok(listener);
        }
        refused.push(listener);
    }
    Err(io::ErrorKind::AddrInUse.into())
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}
