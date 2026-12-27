//! One route in use: its process, the entrances of its profiles, and their life after a fall.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use hp_domain::RouteId;
use hp_domain::route::CheckReport;
use hp_domain::session::{LaunchProblem, NetworkState};
use hp_ipc::worker::{
    Holder, ListenerOpen, ListenerState, Listeners, PORT_UNAVAILABLE, RouteCheck, STATS_TICK,
};
use hp_ipc::{IpcError, RpcRequest};
use hp_platform::sync::lock;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, sleep, sleep_until};
use uuid::Uuid;

use super::link::{CHECKS_IN, Link, NotBegun, Told};
use super::{Door, Entrance, Shared};
use crate::run_state::EntranceRecord;

const BEAT: Duration = Duration::from_secs(5);
/// A process that has missed this many beats hangs.
const MISSED_BEATS: u32 = 3;
/// A profile opened again soon finds the process ready.
const IDLE: Duration = Duration::from_secs(30);
/// Pauses before the starts after a fall. When all of them are used within [`FALLS_IN`], there
/// is no point in going on.
const PAUSES: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_secs(1),
    Duration::from_secs(4),
];
const FALLS_IN: Duration = Duration::from_secs(60);

pub(super) type Answer = oneshot::Sender<Result<Entrance, LaunchProblem>>;

#[derive(Debug)]
pub(super) enum Ask {
    Open {
        listener_id: Uuid,
        /// Whether datagrams come back this way.
        datagrams: bool,
        /// Where it is known to come out.
        approved: Option<IpAddr>,
        reply: Answer,
    },
    FindAgain {
        record: EntranceRecord,
        holder: Holder,
        reply: Answer,
    },
    Hold {
        listener_id: Uuid,
        holder: Holder,
    },
    Close {
        listener_id: Uuid,
        port: u16,
    },
    /// Nothing goes through the entrance any more, or everything again.
    Shut {
        listener_id: Uuid,
        is_shut: bool,
        done: oneshot::Sender<()>,
    },
    /// The entrance begins anew where this computer is now, and shut.
    Reopen {
        listener_id: Uuid,
        done: oneshot::Sender<()>,
    },
    Check {
        wanted: RouteCheck,
        reply: oneshot::Sender<Result<CheckReport, LaunchProblem>>,
    },
    /// The route is not what the process was started with.
    Renew,
    WindUp {
        done: oneshot::Sender<()>,
    },
}

enum Event {
    Ask(Option<Ask>),
    /// The process has ended or does not talk to us any more.
    Fallen,
    Told(RpcRequest),
    Beat,
}

pub(super) struct Way {
    shared: Arc<Shared>,
    route_id: RouteId,
    /// Tells this way from an older one of the same route.
    id: Uuid,
    /// The channel of the process, by which its record is known.
    pipe: Option<String>,
    asks: mpsc::UnboundedReceiver<Ask>,
    /// For the entrances we give out.
    own: mpsc::WeakUnboundedSender<Ask>,
    link: Option<(Link, Told)>,
    entrances: HashMap<Uuid, Lease>,
    falls: VecDeque<Instant>,
    missed: u32,
    /// The route has been changed since, and new profiles go another way. This one has only the
    /// browsers it had then, and no record of its process, which would be taken for the other's.
    is_old: bool,
    /// Where Xray or Tor listens for the process. Pages must not notice it.
    inner_port: Option<u16>,
    next_beat: Instant,
    idle_since: Instant,
}

/// A port we have promised to a profile.
struct Lease {
    record: EntranceRecord,
    holder: Option<Holder>,
    door: watch::Sender<Door>,
    /// Nothing may go through, whatever happens to the process.
    is_shut: bool,
    /// Counted by processes that have fallen over since.
    before: (u64, u64),
}

impl Way {
    pub fn start(shared: Arc<Shared>, route_id: RouteId, id: Uuid) -> mpsc::UnboundedSender<Ask> {
        let (way, sender) = Self::new(shared, route_id, id);
        tokio::spawn(way.run());
        sender
    }

    fn new(shared: Arc<Shared>, route_id: RouteId, id: Uuid) -> (Self, mpsc::UnboundedSender<Ask>) {
        let (sender, asks) = mpsc::unbounded_channel();
        let way = Self {
            shared,
            route_id,
            id,
            pipe: None,
            asks,
            own: sender.downgrade(),
            link: None,
            entrances: HashMap::new(),
            falls: VecDeque::new(),
            missed: 0,
            is_old: false,
            inner_port: None,
            next_beat: Instant::now() + BEAT,
            idle_since: Instant::now(),
        };
        (way, sender)
    }

    async fn run(mut self) {
        loop {
            match self.next().await {
                Event::Ask(None) => return,
                Event::Ask(Some(Ask::WindUp { done })) => {
                    if self.entrances.is_empty() {
                        self.let_go().await;
                    }
                    let _ = done.send(());
                }
                Event::Ask(Some(ask)) => self.answer(ask).await,
                Event::Told(notice) => self.hear(notice),
                Event::Fallen => self.get_up().await,
                Event::Beat => self.beat().await,
            }
        }
    }

    async fn next(&mut self) -> Event {
        let Some((link, told)) = &mut self.link else {
            return Event::Ask(self.asks.recv().await);
        };
        tokio::select! {
            ask = self.asks.recv() => Event::Ask(ask),
            _ = link.process.exited() => Event::Fallen,
            notice = told.recv() => notice.map_or(Event::Fallen, Event::Told),
            () = sleep_until(self.next_beat) => Event::Beat,
        }
    }

    async fn answer(&mut self, ask: Ask) {
        match ask {
            Ask::Open {
                listener_id,
                datagrams,
                approved,
                reply,
            } => {
                let opened = self.open(listener_id, datagrams, approved).await;
                let _ = reply.send(opened);
            }
            Ask::FindAgain {
                record,
                holder,
                reply,
            } => {
                let found = self.find_again(record, holder).await;
                let _ = reply.send(found);
            }
            Ask::Hold {
                listener_id,
                holder,
            } => {
                if let Some(lease) = self.entrances.get_mut(&listener_id) {
                    lease.holder = Some(holder);
                }
                if let Some((link, _)) = &self.link
                    && let Err(error) = link.hold(listener_id, holder).await
                {
                    tracing::warn!(%error, "an entrance does not know its browser");
                }
            }
            Ask::Close { listener_id, port } => {
                self.entrances.remove(&listener_id);
                self.free(port);
                if let Some((link, _)) = &self.link {
                    // Should it fail, the entrance closes after its browser.
                    let _ = link.close(listener_id).await;
                }
                self.idle_since = Instant::now();
                self.renew().await;
            }
            Ask::Shut {
                listener_id,
                is_shut,
                done,
            } => {
                self.shut(listener_id, is_shut).await;
                let _ = done.send(());
            }
            Ask::Reopen { listener_id, done } => {
                self.reopen(listener_id).await;
                let _ = done.send(());
            }
            Ask::Check { wanted, reply } => match self.linked().await {
                Ok(link) => {
                    let check = link.check(wanted);
                    // The process has to live as long as the check may take.
                    self.idle_since = Instant::now() + CHECKS_IN;
                    tokio::spawn(async move {
                        let checked = check.await.map_err(|error| {
                            tracing::error!(%error, "a check came to nothing");
                            LaunchProblem::NoNetwork
                        });
                        let _ = reply.send(checked);
                    });
                }
                Err(problem) => {
                    let _ = reply.send(Err(problem));
                }
            },
            Ask::Renew => {
                self.is_old = true;
                self.renew().await;
            }
            Ask::WindUp { .. } => {}
        }
    }

    /// The process of this route: the one we have, the one from before a crash, or a new one.
    async fn linked(&mut self) -> Result<&Link, LaunchProblem> {
        if self.link.is_none() {
            let state = &self.shared.state;
            let known = {
                let state = state.state();
                let mut workers = state.workers.iter().filter(|_| !self.is_old);
                workers
                    .find(|worker| worker.route_id == self.route_id)
                    .cloned()
            };
            let mut link = None;
            if let Some(known) = known {
                link = Link::find(&known).await;
                self.pipe = Some(known.pipe_name);
            }
            let (link, told) = if let Some(found) = link {
                found
            } else {
                let way = self.shared.routes.full_way(self.route_id).await?;
                let program = self.shared.program(way.program()).await?;
                let started = Link::start(&self.shared.home, self.route_id, way, program).await;
                let (new, told, record) = started.map_err(|error| {
                    tracing::error!(%error, route = %self.route_id, "no network process");
                    LaunchProblem::NoNetwork
                })?;
                self.pipe = Some(record.pipe_name.clone());
                if !self.is_old {
                    state.change(|state| {
                        state
                            .workers
                            .retain(|worker| worker.route_id != record.route_id);
                        state.workers.push(record);
                    });
                }
                (new, told)
            };
            // One that has begun before a crash only tells once more where it listens.
            let started = match link.begin(self.promised_ports()).await {
                Ok(started) => started,
                Err(not_begun) => {
                    link.shut_down().await;
                    self.forget();
                    return Err(match not_begun {
                        NotBegun::Proxy(problem) => problem.into(),
                        NotBegun::Impossible(reason) => {
                            tracing::error!(reason, route = %self.route_id, "no route");
                            LaunchProblem::NoNetwork
                        }
                    });
                }
            };
            self.inner_port = started.inner_port;
            lock(&self.shared.ports).extend(started.inner_port);
            self.shared
                .routes
                .note_kinds(self.route_id, started.found)
                .await;
            self.link = Some((link, told));
            self.missed = 0;
            self.next_beat = Instant::now() + BEAT;
        }
        let link = self.link.as_ref().map(|(link, _)| link);
        link.ok_or(LaunchProblem::NoNetwork)
    }

    async fn open(
        &mut self,
        listener_id: Uuid,
        datagrams: bool,
        approved: Option<IpAddr>,
    ) -> Result<Entrance, LaunchProblem> {
        let wanted = ListenerOpen {
            listener_id,
            port: 0,
            avoid_ports: self.promised_ports(),
            datagrams,
            is_shut: false,
            approved,
        };
        let port = self.linked().await?.open(&wanted).await.map_err(|error| {
            tracing::error!(%error, "no entrance");
            LaunchProblem::NoNetwork
        })?;
        let record = EntranceRecord {
            route_id: self.route_id,
            listener_id: wanted.listener_id,
            port,
            datagrams: wanted.datagrams,
            approved: wanted.approved,
        };
        self.promise(record, None, false)
    }

    async fn find_again(
        &mut self,
        record: EntranceRecord,
        holder: Holder,
    ) -> Result<Entrance, LaunchProblem> {
        let link = self.linked().await?;
        let listeners = link.listeners().await.unwrap_or_default();
        let mut listeners = listeners.iter();
        let open = listeners
            .find(|open| open.listener_id == record.listener_id && open.port == record.port);
        if open.is_none() {
            // Where it leads out by now nobody knows yet.
            reopen(link, &record, Some(holder), true)
                .await
                .map_err(|error| {
                    tracing::warn!(%error, "the port of a browser is lost");
                    lost_port(&error)
                })?;
        }
        // One that has been opened anew, or was shut before, is shut until somebody has looked.
        let is_shut = open.is_none_or(|open| open.is_shut);
        self.promise(record, Some(holder), is_shut)
    }

    /// From now on the port belongs to the profile, whatever happens to the process.
    fn promise(
        &mut self,
        record: EntranceRecord,
        holder: Option<Holder>,
        is_shut: bool,
    ) -> Result<Entrance, LaunchProblem> {
        let way = self.own.upgrade().ok_or(LaunchProblem::NoNetwork)?;
        lock(&self.shared.ports).insert(record.port);
        let (door, state) = watch::channel(Door {
            is_unsure: is_shut,
            ..Door::default()
        });
        let lease = Lease {
            record,
            holder,
            door,
            is_shut,
            before: (0, 0),
        };
        self.entrances.insert(record.listener_id, lease);
        Ok(Entrance {
            record,
            way_id: self.id,
            state,
            way,
        })
    }

    /// Of all profiles, whether their entrances are up now or not.
    fn promised_ports(&self) -> Vec<u16> {
        lock(&self.shared.ports).iter().copied().collect()
    }

    fn free(&self, port: u16) {
        lock(&self.shared.ports).remove(&port);
    }

    fn hear(&mut self, notice: RpcRequest) {
        if notice.method != STATS_TICK {
            return;
        }
        let Ok(news) = serde_json::from_value::<Listeners>(notice.params) else {
            return;
        };
        for listener in news.listeners {
            if let Some(lease) = self.entrances.get(&listener.listener_id) {
                lease.show(&listener);
            }
        }
        self.shared.tell();
    }

    async fn beat(&mut self) {
        self.next_beat = Instant::now() + BEAT;
        if !self.entrances.is_empty() {
            self.idle_since = Instant::now();
        } else if self.idle_since.elapsed() >= IDLE {
            self.let_go().await;
            return;
        }
        let Some((link, _)) = &self.link else { return };
        if link.is_healthy().await {
            self.missed = 0;
            return;
        }
        self.missed += 1;
        if self.missed >= MISSED_BEATS {
            tracing::error!(route = %self.route_id, "a network process hangs");
            // Its end is the next event.
            let _ = link.process.terminate();
        }
    }

    /// Lets an old process go as soon as no browser is left on it. The next one gets a new.
    async fn renew(&mut self) {
        if self.is_old && self.entrances.is_empty() {
            self.let_go().await;
        }
    }

    /// Ends the process when nobody needs it.
    async fn let_go(&mut self) {
        if let Some((link, _)) = self.link.take() {
            link.shut_down().await;
        }
        self.forget();
    }

    fn forget(&mut self) {
        if let Some(port) = self.inner_port.take() {
            self.free(port);
        }
        if let Some(pipe) = self.pipe.take() {
            let state = &self.shared.state;
            state.change(|state| state.workers.retain(|worker| worker.pipe_name != pipe));
        }
    }

    /// The process is gone. The browsers have no network until another one listens on the same
    /// ports.
    async fn get_up(&mut self) {
        if let Some((link, _)) = self.link.take() {
            let code = link.process.exit_code();
            tracing::error!(route = %self.route_id, ?code, "a network process has fallen over");
            // It may be alive and only not talk to us. Two would fight for the ports.
            let _ = link.process.terminate();
        }
        self.forget();
        // Without a proxy the next process goes out from wherever this computer is by then, and a
        // route that has been changed leads elsewhere.
        let is_unsure = self.route_id == RouteId::DIRECT || self.is_old;
        for lease in self.entrances.values_mut() {
            lease.is_shut |= is_unsure;
            lease.fall();
            lease.door.send_modify(|door| door.is_unsure |= is_unsure);
        }
        self.shared.tell();
        while !self.entrances.is_empty() {
            self.falls.retain(|fall| fall.elapsed() < FALLS_IN);
            let Some(pause) = PAUSES.get(self.falls.len()) else {
                tracing::error!(route = %self.route_id, "the network does not stay up");
                let all: Vec<Uuid> = self.entrances.keys().copied().collect();
                for listener_id in all {
                    self.lose(listener_id, LaunchProblem::NetworkLost);
                }
                break;
            };
            sleep(*pause).await;
            self.falls.push_back(Instant::now());
            if self.stand_up().await {
                break;
            }
        }
        self.idle_since = Instant::now();
        self.shared.tell();
    }

    async fn shut(&mut self, listener_id: Uuid, is_shut: bool) {
        let Some(lease) = self.entrances.get_mut(&listener_id) else {
            return;
        };
        lease.is_shut = is_shut;
        lease.door.send_modify(|door| door.is_unsure &= is_shut);
        let Some((link, _)) = &self.link else { return };
        if let Err(error) = link.shut(listener_id, is_shut).await {
            tracing::error!(%error, "an entrance is not shut");
            if is_shut {
                // The next process opens it shut.
                let _ = link.process.terminate();
            }
        }
    }

    async fn reopen(&mut self, listener_id: Uuid) {
        let (Some((link, _)), Some(lease)) = (&self.link, self.entrances.get_mut(&listener_id))
        else {
            return;
        };
        // Should it fail, the next one does not open either.
        let _ = link.close(listener_id).await;
        lease.is_shut = true;
        lease.fall();
        let opened = reopen(link, &lease.record, lease.holder, lease.is_shut).await;
        match opened {
            Ok(()) => lease.door.send_modify(|door| door.state.is_down = false),
            Err(error) => {
                tracing::error!(%error, "an entrance does not open again");
                self.lose(listener_id, lost_port(&error));
            }
        }
        self.shared.tell();
    }

    /// Starts a process and opens every entrance on its port. `false`: it fell over again.
    async fn stand_up(&mut self) -> bool {
        if self.linked().await.is_err() {
            return false;
        }
        let leases: Vec<_> = self
            .entrances
            .values()
            .map(|lease| (lease.record, lease.holder, lease.is_shut))
            .collect();
        for (record, holder, is_shut) in leases {
            let Some((link, _)) = &self.link else {
                return false;
            };
            match reopen(link, &record, holder, is_shut).await {
                Ok(()) => {
                    if let Some(lease) = self.entrances.get(&record.listener_id) {
                        lease.door.send_modify(|door| door.state.is_down = false);
                    }
                }
                Err(error) if lost_port(&error) == LaunchProblem::PortTaken => {
                    tracing::error!(port = record.port, "somebody has taken the port");
                    self.lose(record.listener_id, LaunchProblem::PortTaken);
                }
                Err(error) => {
                    tracing::error!(%error, "an entrance does not open again");
                    if let Some((link, _)) = self.link.take() {
                        let _ = link.process.terminate();
                    }
                    self.forget();
                    return false;
                }
            }
        }
        true
    }

    /// The port may be given to somebody else, so the browser must end. It is freed when the
    /// profile lets its entrance go.
    fn lose(&mut self, listener_id: Uuid, problem: LaunchProblem) {
        if let Some(lease) = self.entrances.remove(&listener_id) {
            lease.door.send_modify(|door| door.lost = Some(problem));
        }
    }
}

impl Lease {
    fn show(&self, news: &ListenerState) {
        let state = NetworkState {
            up: self.before.0 + news.up_bytes,
            down: self.before.1 + news.down_bytes,
            trouble: news.trouble,
            is_down: false,
        };
        self.door.send_modify(|door| door.state = state);
    }

    /// The next process counts from zero.
    fn fall(&mut self) {
        self.door.send_modify(|door| {
            door.state.is_down = true;
            door.state.trouble = None;
            self.before = (door.state.up, door.state.down);
        });
    }
}

async fn reopen(
    link: &Link,
    record: &EntranceRecord,
    holder: Option<Holder>,
    is_shut: bool,
) -> Result<(), IpcError> {
    let wanted = ListenerOpen {
        listener_id: record.listener_id,
        port: record.port,
        avoid_ports: Vec::new(),
        datagrams: record.datagrams,
        is_shut,
        approved: record.approved,
    };
    link.open(&wanted).await?;
    match holder {
        Some(holder) => link.hold(record.listener_id, holder).await,
        None => Ok(()),
    }
}

fn lost_port(error: &IpcError) -> LaunchProblem {
    match error {
        IpcError::Rpc(error) if error.code == PORT_UNAVAILABLE => LaunchProblem::PortTaken,
        _ => LaunchProblem::NetworkLost,
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use hp_domain::SystemClock;
    use hp_domain::settings::FileSettings;
    use hp_platform::paths::{AppMode, DataRoots};
    use hp_platform::test_support::MemoryKeychain;
    use hp_store::{Store, Vault};
    use tokio::sync::broadcast;

    use super::*;
    use crate::app_env::AppEnv;
    use crate::network::NetworkService;
    use crate::routes::RoutesService;
    use crate::run_state::StateFile;

    /// The browser goes on for a moment, and nobody else may get its port meanwhile.
    #[tokio::test]
    async fn a_lost_port_is_free_only_when_its_profile_lets_go() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), Arc::new(SystemClock)).await;
        let store = store.unwrap();
        let vault = Vault::new(store.clone(), Arc::new(MemoryKeychain::default()), "0123");
        let events = broadcast::Sender::new(16);
        let roots = DataRoots::from(
            dir.path().to_path_buf(),
            AppMode::Portable,
            &FileSettings::default(),
        );
        let env = AppEnv {
            exe: dir.path().join("nobody"),
            roots,
            version: "1.2.3",
            commit: "",
            built_at: None,
        };
        let routes = RoutesService::new(store, vault, events.clone(), || None);
        let state = Arc::new(StateFile::open(dir.path()));
        let network = NetworkService::new(&env, "0123".to_owned(), routes, state, events);

        let shared = Arc::clone(&network.shared);
        let (mut way, _asks) = Way::new(shared, RouteId::DIRECT, Uuid::new_v4());
        let record = EntranceRecord {
            route_id: RouteId::DIRECT,
            listener_id: Uuid::new_v4(),
            port: 4711,
            datagrams: false,
            approved: None,
        };
        let entrance = way.promise(record, None, false).unwrap();
        way.lose(record.listener_id, LaunchProblem::PortTaken);
        assert_eq!(entrance.lost().await, LaunchProblem::PortTaken);
        assert_eq!(network.ports(), [4711]);
        drop(entrance);
        if let Some(ask) = way.asks.recv().await {
            way.answer(ask).await;
        }
        assert_eq!(network.ports(), [] as [u16; 0]);
    }
}
