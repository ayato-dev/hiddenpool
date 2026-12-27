//! The entrance of one profile: a port of this computer that speaks `SOCKS5`.

mod association;
mod handshake;
mod meter;
mod nameless;
mod wire;

use std::io;
use std::net::TcpListener as StdListener;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hp_domain::route::{HopProblem, NetProblem};
use tokio::io::{AsyncWriteExt, copy_bidirectional_with_sizes};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};
use tokio::time::{Instant, sleep, timeout};
use tokio_util::sync::{CancellationToken, DropGuard};

use self::handshake::{Reply, Request};
use self::meter::{Meter, Metered};
use crate::check::Probes;
use crate::{Route, Target, address};

pub use self::meter::Counts;

const HANDSHAKE: Duration = Duration::from_secs(10);
const CONNECTED: Duration = Duration::from_secs(20);
const COPY_BUFFER: usize = 16 * 1024;
/// Whoever waits no longer than this has not lost anything, and nobody has to hear of it.
const HICCUP: Duration = Duration::from_secs(1);
/// A pause after a failed accept, which happens when the system runs out of something.
const AFTER_ERROR: Duration = Duration::from_millis(100);

/// How much one entrance, and all of them together, may hold open.
#[derive(Debug, Clone)]
pub struct Limits {
    pub connections: usize,
    pub associations: usize,
    /// Shared by the entrances of a process. Whoever comes in takes from it, before a word is
    /// said about what they want.
    pub everywhere: Arc<Semaphore>,
}

impl Limits {
    pub const CONNECTIONS_EVERYWHERE: usize = 4096;

    pub fn new(everywhere: Arc<Semaphore>) -> Self {
        Self {
            connections: 512,
            associations: 64,
            everywhere,
        }
    }
}

/// Closes with all its connections when dropped.
#[derive(Debug)]
pub struct Entrance {
    port: u16,
    gate: Arc<Gate>,
    _open: DropGuard,
}

#[derive(Debug)]
struct Gate {
    route: Arc<Route>,
    /// Whether the check of the route saw datagrams come back.
    datagrams: bool,
    /// Servers that tell the address of datagrams.
    stun: Vec<Target>,
    connections: Semaphore,
    associations: Semaphore,
    everywhere: Arc<Semaphore>,
    meter: Meter,
    /// What is wrong with a proxy, not with a site, until a connection succeeds.
    trouble: watch::Sender<Option<HopProblem>>,
    /// Ends whatever goes through. `None`: the entrance is shut.
    passage: Mutex<Option<CancellationToken>>,
    /// Since when nobody knows where new connections would come out: they wait.
    held: watch::Sender<Option<Instant>>,
}

impl Entrance {
    /// Lets connections in at `listener`. `probes`: the services that tell an address. One that
    /// `is_shut` lets nothing through until [`Self::shut`] says otherwise.
    /// Must be called inside a runtime.
    pub fn open(
        listener: StdListener,
        route: Arc<Route>,
        datagrams: bool,
        probes: &Probes,
        limits: Limits,
        is_shut: bool,
    ) -> io::Result<Self> {
        let port = listener.local_addr()?.port();
        let listener = TcpListener::from_std(listener)?;
        let gate = Arc::new(Gate {
            datagrams: datagrams && route.carries_datagrams(),
            route,
            stun: probes.stun.clone(),
            connections: Semaphore::new(limits.connections),
            associations: Semaphore::new(limits.associations),
            everywhere: limits.everywhere,
            meter: Meter::default(),
            trouble: watch::Sender::new(None),
            passage: Mutex::new((!is_shut).then(CancellationToken::new)),
            held: watch::Sender::new(None),
        });
        let closing = CancellationToken::new();
        if gate.route.is_near() && !probes.v4.is_empty() {
            let (gate, pages, closing) = (Arc::clone(&gate), probes.v4.clone(), closing.clone());
            let watch = async move { wire::watch(&gate, &pages).await };
            tokio::spawn(closing.run_until_cancelled_owned(watch));
        }
        tokio::spawn(let_in(listener, Arc::clone(&gate), closing.clone()));
        Ok(Self {
            port,
            gate,
            _open: closing.drop_guard(),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Lets nothing through from now on, and ends what is open. Or lets through again.
    pub fn shut(&self, is_shut: bool) {
        let mut passage = self.gate.passage();
        if is_shut {
            if let Some(open) = passage.take() {
                open.cancel();
            }
        } else {
            passage.get_or_insert_default();
            // Somebody has looked, and the way is good.
            self.gate.trouble.send_replace(None);
            self.gate.hold(false);
        }
    }

    /// Everything that went through since the entrance opened.
    pub fn counts(&self) -> Counts {
        self.gate.meter.counts()
    }

    /// What is wrong with a proxy behind this entrance now.
    pub fn trouble(&self) -> Option<HopProblem> {
        if self.gate.route.has_moved() {
            let problem = NetProblem::Moved;
            return Some(HopProblem { hop: 0, problem });
        }
        let held = *self.gate.held.borrow();
        if held.is_some_and(|since| since.elapsed() >= HICCUP) {
            let problem = NetProblem::HungUp;
            return Some(HopProblem { hop: 0, problem });
        }
        *self.gate.trouble.borrow()
    }
}

async fn let_in(listener: TcpListener, gate: Arc<Gate>, closing: CancellationToken) {
    loop {
        let accepted = tokio::select! {
            () = closing.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok((stream, _)) => {
                // A browser hears at once that there is no way.
                let Some(open) = gate.passage().clone() else {
                    continue;
                };
                let (gate, closing) = (Arc::clone(&gate), closing.clone());
                tokio::spawn(async move {
                    let served = open.run_until_cancelled(gate.serve(stream));
                    closing.run_until_cancelled(served).await;
                });
            }
            Err(error) => {
                tracing::warn!(kind = ?error.kind(), "a connection was not accepted");
                sleep(AFTER_ERROR).await;
            }
        }
    }
}

impl Gate {
    fn passage(&self) -> MutexGuard<'_, Option<CancellationToken>> {
        self.passage.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn hold(&self, is_held: bool) {
        self.held.send_if_modified(|held| {
            let changes = held.is_some() != is_held;
            if changes {
                *held = is_held.then(Instant::now);
            }
            changes
        });
    }

    fn is_held(&self) -> bool {
        self.held.borrow().is_some()
    }

    async fn is_free(&self) {
        // The sender lives as long as this gate.
        let _ = self.held.subscribe().wait_for(Option::is_none).await;
    }

    /// Opens something by the way, but only while it is known where it leads out.
    async fn beyond<T, F>(&self, open: impl Fn() -> F) -> Result<T, HopProblem>
    where
        F: Future<Output = Result<T, HopProblem>>,
    {
        loop {
            self.is_free().await;
            let opened = open().await;
            // What was opened at the very moment may have come out elsewhere.
            if opened.is_err() || !self.is_held() {
                return opened;
            }
        }
    }

    async fn serve(&self, mut stream: TcpStream) {
        let Ok(_everywhere) = self.everywhere.try_acquire() else {
            self.meter.turn_away();
            return;
        };
        // Whoever does not speak SOCKS5 gets no answer at all: a page that knocks on the ports
        // of this computer must not learn what is here.
        let Ok(Some(request)) = timeout(HANDSHAKE, handshake::read(&mut stream)).await else {
            return;
        };
        let served = match request {
            Request::Connect(target) => self.connect(stream, &target).await,
            Request::Associate { port } => self.associate(stream, port).await,
            Request::Refuse(reply) => handshake::answer(&mut stream, reply).await,
        };
        if let Err(error) = served {
            tracing::trace!(kind = ?error.kind(), "a connection ended early");
        }
    }

    async fn connect(&self, mut stream: TcpStream, target: &Target) -> io::Result<()> {
        if !self.route.allows(&target.host) {
            return handshake::answer(&mut stream, Reply::Forbidden).await;
        }
        let Ok(_here) = self.connections.try_acquire() else {
            self.meter.turn_away();
            return handshake::answer(&mut stream, Reply::Failed).await;
        };
        let _open = self.meter.connection();
        let site = self.beyond(|| self.route.connect(target));
        let mut site = match timeout(CONNECTED, site).await {
            Ok(Ok(site)) => {
                self.trouble
                    .send_if_modified(|trouble| trouble.take().is_some());
                site
            }
            Ok(Err(problem)) => {
                self.note(problem);
                return handshake::answer(&mut stream, problem.problem.into()).await;
            }
            Err(_) => return handshake::answer(&mut stream, Reply::Silent).await,
        };
        stream.set_nodelay(true)?;
        handshake::answer(&mut stream, Reply::Done).await?;
        let mut browser = Metered::new(stream, &self.meter);
        copy_bidirectional_with_sizes(&mut browser, &mut site, COPY_BUFFER, COPY_BUFFER).await?;
        Ok(())
    }

    async fn associate(&self, mut stream: TcpStream, port: u16) -> io::Result<()> {
        if !self.datagrams {
            return handshake::answer(&mut stream, Reply::NotSupported).await;
        }
        let Ok(_here) = self.associations.try_acquire() else {
            self.meter.turn_away();
            return handshake::answer(&mut stream, Reply::Failed).await;
        };
        let way = self.beyond(|| self.route.datagrams());
        let way = match timeout(CONNECTED, way).await {
            Ok(Ok(way)) => way,
            Ok(Err(problem)) => {
                self.note(problem);
                return handshake::answer(&mut stream, problem.problem.into()).await;
            }
            Err(_) => return handshake::answer(&mut stream, Reply::Silent).await,
        };
        let relay = tokio::net::UdpSocket::from_std(hp_platform::net::loopback_datagrams()?)?;
        let mut answer = vec![5, Reply::Done as u8, 0];
        address::put(&mut answer, &relay.local_addr()?.into());
        stream.write_all(&answer).await?;

        let _open = self.meter.association();
        let is_held = || self.is_held();
        association::serve(stream, &relay, port, way, &self.stun, &self.meter, &is_held).await;
        Ok(())
    }

    fn note(&self, problem: HopProblem) {
        if problem.problem.is_about_the_proxy() {
            self.trouble.send_replace(Some(problem));
        }
    }
}
