//! A VPN of one route, inside this process: no driver, no rights of an administrator, and
//! nothing that Windows or another program could go through (03 §5.5, §5.6).

pub(crate) mod engine;
pub(crate) mod mask;
mod names;
pub(crate) mod stack;

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use hp_domain::host::Host;
use hp_domain::route::NetProblem;
use hp_domain::route::tunnel::{Tunnel as Written, TunnelKeys};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::sync::{CancellationToken, DropGuard};

use self::engine::Engine;
use self::names::{Names, Silence};
use self::stack::{Letters, Stack};
use crate::dial::{self, Miss};
use crate::{Dialer, Stream, Target, policy};

/// Two greetings and a little.
const SERVER_ANSWERS: Duration = Duration::from_secs(12);

/// Closes with all its connections when dropped.
pub struct Tunnel {
    written: Arc<Written>,
    stack: Arc<Stack>,
    names: Names,
    is_alive: watch::Receiver<bool>,
    engine: JoinHandle<()>,
    _running: DropGuard,
}

impl Tunnel {
    /// Waits until a server has answered.
    pub async fn start(
        written: Written,
        keys: &TunnelKeys,
        dialer: Arc<dyn Dialer>,
    ) -> Result<Self, NetProblem> {
        let stack = Stack::new(&written.addresses, written.mtu);
        let (alive, mut is_alive) = watch::channel(false);
        let engine = Engine::new(&written, keys, Arc::clone(&stack), dialer, alive);
        let engine = engine.await.map_err(Miss::of_server)?;
        let ending = CancellationToken::new();
        let running = ending.clone().drop_guard();
        let engine = tokio::spawn(async move {
            ending.run_until_cancelled(engine.run()).await;
        });
        let first = async { is_alive.wait_for(|is_alive| *is_alive).await.is_ok() };
        if !timeout(SERVER_ANSWERS, first).await.unwrap_or_default() {
            return Err(NetProblem::ServerSilent);
        }
        let written = Arc::new(written);
        let names = Names::new(Arc::clone(&stack), &written.dns, |ip| written.leads_to(ip));
        Ok(Self {
            names,
            written,
            stack,
            is_alive,
            engine,
            _running: running,
        })
    }

    /// The engine works until the end, so it has ended only when it has fallen over.
    pub fn has_fallen(&self) -> bool {
        self.engine.is_finished()
    }

    /// The addresses of `host` the tunnel leads to, with those of IPv6 or without them.
    async fn find(&self, host: &Host, has_six: bool) -> Result<Vec<IpAddr>, NetProblem> {
        let found = match host {
            Host::Ip(ip) => vec![*ip],
            Host::Name(name) => {
                let found = self.names.look_up(name).await;
                found.map_err(|Silence| self.blame(NetProblem::SiteSilent))?
            }
        };
        if found.is_empty() {
            return Err(self.blame(NetProblem::SiteNotFound));
        }
        let mut found = policy::sift(found)?;
        found.retain(|ip| self.written.leads_to(*ip) && (has_six || ip.is_ipv4()));
        if found.is_empty() {
            return Err(NetProblem::NoNetwork);
        }
        Ok(found)
    }

    pub async fn connect(&self, target: &Target, has_six: bool) -> Result<Stream, NetProblem> {
        let found = self.find(&target.host, has_six).await?;
        let connect = |ip| self.stack.connect(SocketAddr::new(ip, target.port));
        match dial::race(found, connect).await {
            Ok(connection) => Ok(Box::new(connection)),
            Err(error) => Err(match error.kind() {
                io::ErrorKind::ConnectionRefused => self.blame(NetProblem::SiteRefused),
                io::ErrorKind::NetworkUnreachable => NetProblem::NoNetwork,
                _ => self.blame(NetProblem::SiteSilent),
            }),
        }
    }

    /// Silence of a site is the fault of a server that is silent itself.
    fn blame(&self, problem: NetProblem) -> NetProblem {
        if *self.is_alive.borrow() {
            problem
        } else {
            NetProblem::ServerSilent
        }
    }

    pub fn datagrams(self: &Arc<Self>, has_six: bool) -> Result<Datagrams, NetProblem> {
        let letters = self.stack.datagrams().map_err(|_| NetProblem::NoNetwork)?;
        Ok(Datagrams {
            tunnel: Arc::clone(self),
            letters,
            has_six,
        })
    }
}

/// Datagrams of one association inside the tunnel.
pub struct Datagrams {
    tunnel: Arc<Tunnel>,
    letters: Letters,
    has_six: bool,
}

impl Datagrams {
    /// The address of `host`, if the tunnel leads there.
    pub fn find(&self, host: Host) -> impl Future<Output = Option<IpAddr>> + use<> {
        let (tunnel, has_six) = (Arc::clone(&self.tunnel), self.has_six);
        async move { tunnel.find(&host, has_six).await.ok()?.first().copied() }
    }

    pub fn send(&self, to: SocketAddr, data: &[u8]) {
        self.letters.send(to, data);
    }

    pub async fn receive(&self, buffer: &mut [u8]) -> (usize, SocketAddr) {
        self.letters.receive(buffer).await
    }
}

pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    fill(&mut bytes);
    bytes
}

/// The system always has numbers by chance; without them there would be no keys either.
fn fill(bytes: &mut [u8]) {
    if let Err(error) = getrandom::fill(bytes) {
        tracing::error!(%error, "the system gives no random numbers");
    }
}
