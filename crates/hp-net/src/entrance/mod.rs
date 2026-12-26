//! The entrance of one profile: a port of this computer that speaks `SOCKS5`.

mod association;
mod handshake;
mod meter;
mod nameless;

use std::io;
use std::net::TcpListener as StdListener;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hp_domain::route::{HopProblem, NetProblem};
use tokio::io::{AsyncWriteExt, copy_bidirectional_with_sizes};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};
use tokio::time::{sleep, timeout};
use tokio_util::sync::{CancellationToken, DropGuard};

use self::handshake::{Reply, Request};
use self::meter::{Meter, Metered};
use crate::{Route, Target, address};

pub use self::meter::Counts;

const HANDSHAKE: Duration = Duration::from_secs(10);
const CONNECTED: Duration = Duration::from_secs(20);
const COPY_BUFFER: usize = 16 * 1024;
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
}

impl Entrance {
    /// Lets connections in at `listener`. `stun`: servers that tell the address of datagrams.
    /// One that `is_shut` lets nothing through until [`Self::shut`] says otherwise.
    /// Must be called inside a runtime.
    pub fn open(
        listener: StdListener,
        route: Arc<Route>,
        datagrams: bool,
        stun: Vec<Target>,
        limits: Limits,
        is_shut: bool,
    ) -> io::Result<Self> {
        let port = listener.local_addr()?.port();
        let listener = TcpListener::from_std(listener)?;
        let gate = Arc::new(Gate {
            datagrams: datagrams && route.carries_datagrams(),
            route,
            stun,
            connections: Semaphore::new(limits.connections),
            associations: Semaphore::new(limits.associations),
            everywhere: limits.everywhere,
            meter: Meter::default(),
            trouble: watch::Sender::new(None),
            passage: Mutex::new((!is_shut).then(CancellationToken::new)),
        });
        let closing = CancellationToken::new();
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
        let mut site = match timeout(CONNECTED, self.route.connect(target)).await {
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
        let way = match timeout(CONNECTED, self.route.datagrams()).await {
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
        association::serve(stream, &relay, port, way, &self.stun, &self.meter).await;
        Ok(())
    }

    fn note(&self, problem: HopProblem) {
        if problem.problem.is_about_the_proxy() {
            self.trouble.send_replace(Some(problem));
        }
    }
}
