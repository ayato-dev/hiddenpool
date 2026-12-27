//! A way out: straight, or through one proxy after another.

mod datagrams;
mod explore;
mod http;
mod shadowsocks;
mod socks4;
mod socks5;

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use hp_domain::Secret;
use hp_domain::host::Host;
use hp_domain::route::tor::Tor;
use hp_domain::route::tunnel::{self, TunnelKeys};
use hp_domain::route::xray::{Server, ServerKeys};
use hp_domain::route::{Hop, HopProblem, NetProblem, Protocol, ProxyProblem};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use uuid::Uuid;

pub(crate) use self::datagrams::{Datagrams, unpack};
pub use self::explore::{Explored, Unexplored};
use self::shadowsocks::Cryptor;
pub(crate) use self::socks5::greet;
use crate::dial::{self, Dialer, Miss};
use crate::program::{Program, tor, xray};
use crate::tls::{self, NoTls, Trust};
use crate::tunnel::Tunnel;
use crate::{Target, policy};

/// How long the first proxy has to answer a connection.
const SERVER_ANSWERS: Duration = Duration::from_secs(8);
/// How long the others wait in Tor for the first connection.
const FOLLOWS: Duration = Duration::from_secs(5);

/// Gives the straight way of one entrance. It may keep to what this computer is at that moment.
pub type Straight = fn() -> Arc<dyn Dialer>;

/// A connection, whatever is under it.
pub type Stream = Box<dyn Duplex>;

pub trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}
impl<S: AsyncRead + AsyncWrite + Send + Unpin> Duplex for S {}

/// A proxy that can never work as it was written down.
#[derive(Debug, thiserror::Error)]
pub enum BadHop {
    #[error("a way through proxies has at least one")]
    None,
    /// A check has to find out first.
    #[error("nobody knows what kind of proxy it is")]
    Unknown,
    #[error(transparent)]
    Written(#[from] ProxyProblem),
    #[error("TLS cannot be used here: {0}")]
    Tls(#[from] tokio_rustls::rustls::Error),
}

/// The way of a profile to the network.
pub struct Route {
    dialer: Arc<dyn Dialer>,
    /// Empty for the straight way and for a tunnel.
    hops: Vec<Ready>,
    tunnel: Option<Arc<Tunnel>>,
    /// The program that is the only hop.
    program: Option<Arc<Program>>,
    /// Only in Tor: whether somebody has been through already. Connections that begin together
    /// get circuits, and so addresses, of their own; those that come later follow the first.
    trodden: Option<Mutex<bool>>,
    /// For the straight way: begins it anew for every entrance.
    straight: Option<Straight>,
}

impl fmt::Debug for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Route")
            .field("hops", &self.hops.len())
            .field("tunnel", &self.tunnel.is_some())
            .finish_non_exhaustive()
    }
}

/// A proxy with everything prepared to speak to it.
struct Ready {
    hop: Hop,
    server: Target,
    kit: Kit,
}

enum Kit {
    Http,
    Https(TlsConnector),
    Socks4,
    Socks5,
    Shadowsocks(Box<Cryptor>),
}

impl Route {
    /// Straight to the site: the real address of this computer.
    pub fn direct(dialer: Arc<dyn Dialer>) -> Self {
        Self {
            dialer,
            hops: Vec::new(),
            tunnel: None,
            program: None,
            trodden: None,
            straight: None,
        }
    }

    /// Straight to the site, for every entrance from where this computer is when it opens.
    pub fn straight(begin: Straight) -> Self {
        Self {
            straight: Some(begin),
            ..Self::direct(begin())
        }
    }

    /// This computer goes online from elsewhere now, and nothing goes this way any more.
    pub fn has_moved(&self) -> bool {
        self.hops.is_empty() && self.tunnel.is_none() && self.dialer.is_gone()
    }

    /// Through a VPN. Waits until its server has answered.
    pub async fn tunnel(
        written: tunnel::Tunnel,
        keys: &TunnelKeys,
        dialer: Arc<dyn Dialer>,
    ) -> Result<Self, NetProblem> {
        let tunnel = Tunnel::start(written, keys, Arc::clone(&dialer)).await?;
        Ok(Self {
            dialer,
            hops: Vec::new(),
            tunnel: Some(Arc::new(tunnel)),
            program: None,
            trodden: None,
            straight: None,
        })
    }

    /// Through a server that is spoken to by Xray, the program at `path`. It listens on none of
    /// the ports in `avoid`.
    pub async fn xray(
        path: &Path,
        avoid: &[u16],
        server: &Server,
        keys: &ServerKeys,
        dialer: Arc<dyn Dialer>,
    ) -> Result<Self, NetProblem> {
        let started = Program::start(path, avoid, |door| Ok(xray::start(server, keys, door)));
        let (program, hop) = started.await?;
        Self::behind(Arc::new(program), hop, dialer)
    }

    /// Through Tor, the program at `path`. Waits until it has come into its network. `folder`
    /// is for what it knows of it. It listens on none of the ports in `avoid`.
    pub async fn tor(
        path: &Path,
        avoid: &[u16],
        folder: &Path,
        tor: &Tor,
        bridges: &str,
        dialer: Arc<dyn Dialer>,
    ) -> Result<Self, NetProblem> {
        let start = |door: &_| tor::start(tor, bridges, folder, path, door);
        let (program, hop) = Program::start(path, avoid, start).await?;
        let route = Self::behind(Arc::new(program), hop, dialer)?;
        Ok(Self {
            trodden: Some(Mutex::new(false)),
            ..route
        })
    }

    fn behind(
        program: Arc<Program>,
        hop: Hop,
        dialer: Arc<dyn Dialer>,
    ) -> Result<Self, NetProblem> {
        let route = Self::through(vec![hop], dialer);
        Ok(Self {
            program: Some(program),
            ..route.map_err(|_| NetProblem::ProgramFailed)?
        })
    }

    /// The same way for the profile behind one entrance. Tor gives each of them an address of
    /// its own, so that sites do not see that they belong together. The straight way begins
    /// where this computer is now.
    pub fn apart(self: Arc<Self>, listener_id: Uuid) -> Arc<Self> {
        if let Some(begin) = self.straight {
            return Arc::new(Self::straight(begin));
        }
        let hop = self.hops.first().map(|ready| &ready.hop);
        let (true, Some(program), Some(hop)) = (self.is_tor(), &self.program, hop) else {
            return self;
        };
        let mut proxy = hop.proxy.clone();
        proxy.login = listener_id.simple().to_string();
        let hop = Hop {
            proxy,
            password: Secret::new(hop.password.expose().clone()),
        };
        match Self::behind(Arc::clone(program), hop, Arc::clone(&self.dialer)) {
            Ok(route) => Arc::new(Self {
                trodden: Some(Mutex::new(false)),
                ..route
            }),
            // The same hop has been good a moment ago.
            Err(_) => self,
        }
    }

    /// Whether a page may go to `host` this way.
    pub fn allows(&self, host: &Host) -> bool {
        policy::allows(host) || self.is_tor() && policy::is_onion(host)
    }

    /// Through the proxies, the first one first.
    pub fn through(hops: Vec<Hop>, dialer: Arc<dyn Dialer>) -> Result<Self, BadHop> {
        if hops.is_empty() {
            return Err(BadHop::None);
        }
        let hops = hops.into_iter().map(Ready::new).collect::<Result<_, _>>()?;
        Ok(Self {
            dialer,
            hops,
            tunnel: None,
            program: None,
            trodden: None,
            straight: None,
        })
    }

    /// The port of the program that is a part of this way.
    pub fn inner_port(&self) -> Option<u16> {
        let first = self.program.as_ref().and(self.hops.first());
        first.map(|ready| ready.server.port)
    }

    /// Nothing goes through any more, and nothing will.
    pub fn has_fallen(&self) -> bool {
        let tunnel = self.tunnel.as_ref();
        tunnel.is_some_and(|tunnel| tunnel.has_fallen())
            || self
                .program
                .as_ref()
                .is_some_and(|program| program.has_ended())
    }

    /// What it means when nothing at all comes through. Xray does not say that its server is
    /// silent: every site seems to be.
    pub(crate) fn told(&self, trouble: HopProblem) -> HopProblem {
        match &self.program {
            Some(program) if !self.is_tor() && !program.has_ended() => HopProblem {
                hop: 0,
                problem: NetProblem::ServerSilent,
            },
            _ => trouble,
        }
    }

    /// Opens a connection to `target`.
    pub async fn connect(&self, target: &Target) -> Result<Stream, HopProblem> {
        let at = |hop| move |problem| HopProblem { hop, problem };
        if !self.allows(&target.host) {
            return Err(at(0)(NetProblem::Forbidden));
        }
        if self.has_moved() {
            return Err(at(0)(NetProblem::Moved));
        }
        // Before anything else: with a tunnel there is no straight way.
        if let Some(tunnel) = &self.tunnel {
            return tunnel.connect(target).await.map_err(at(0));
        }
        if self.hops.is_empty() {
            return match dial::reach(&*self.dialer, target, policy::allows_address).await {
                Ok(stream) => Ok(Box::new(stream)),
                Err(miss) => Err(at(0)(miss.of_site())),
            };
        }
        let Some(trodden) = &self.trodden else {
            return self.beyond_the_proxies(target).await;
        };
        // The first may be on its way to a site that is not there.
        let Ok(mut trodden) = timeout(FOLLOWS, trodden.lock()).await else {
            return self.beyond_the_proxies(target).await;
        };
        if *trodden {
            drop(trodden);
            return self.beyond_the_proxies(target).await;
        }
        let first = self.beyond_the_proxies(target).await;
        *trodden = first.is_ok();
        first
    }

    pub(crate) fn is_tor(&self) -> bool {
        self.trodden.is_some()
    }

    /// A connection to `target` from the last proxy, or from here when there are none yet.
    /// `target` may be another proxy, so nobody judges it.
    async fn beyond_the_proxies(&self, target: &Target) -> Result<Stream, HopProblem> {
        let at = |hop| move |problem| HopProblem { hop, problem };
        let first = self.hops.first().map_or(target, |first| &first.server);
        let mut stream: Stream = Box::new(self.reach(first).await.map_err(at(0))?);
        for (number, hop) in self.hops.iter().enumerate() {
            let next = self
                .hops
                .get(number + 1)
                .map_or(target, |next| &next.server);
            stream = hop.pass(stream, next).await.map_err(at(number))?;
        }
        Ok(stream)
    }

    /// Whether the way is only another program of this computer or of the home network, which is
    /// switched on and off by hand. Behind such a one a proxy elsewhere still hides everything,
    /// and our own programs go nowhere without their server.
    pub fn is_near(&self) -> bool {
        if self.hops.is_empty() {
            return self.tunnel.is_none() && self.dialer.is_near();
        }
        self.program.is_none() && self.hops.iter().all(|ready| ready.hop.proxy.is_near())
    }

    /// The proxy that is to blame when it takes every connection and none leads anywhere.
    pub(crate) fn silent(&self) -> Option<HopProblem> {
        let hop = self.hops.len().checked_sub(1)?;
        let problem = NetProblem::ServerSilent;
        Some(HopProblem { hop, problem })
    }

    /// Whether the way may come out elsewhere without any proxy breaking off: past a program that
    /// was switched off, or past the VPN of the computer.
    pub fn may_lead_elsewhere(&self) -> bool {
        self.is_near() || self.hops.is_empty() && self.tunnel.is_none()
    }

    /// Whether datagrams may go this way at all. Whether the proxy lets them through shows
    /// only a check.
    pub fn carries_datagrams(&self) -> bool {
        match self.hops.as_slice() {
            [] => true,
            [hop] => !self.is_tor() && matches!(hop.kit, Kit::Socks5 | Kit::Shadowsocks(_)),
            _ => false,
        }
    }

    /// Opens a place to send datagrams from, one for every association.
    pub(crate) async fn datagrams(&self) -> Result<Datagrams, HopProblem> {
        if self.has_moved() {
            let problem = NetProblem::Moved;
            return Err(HopProblem { hop: 0, problem });
        }
        if let Some(tunnel) = &self.tunnel {
            let opened = tunnel.datagrams().map(Datagrams::Tunnel);
            return opened.map_err(|problem| HopProblem { hop: 0, problem });
        }
        let opened = match self.hops.as_slice() {
            [] => Datagrams::direct(Arc::clone(&self.dialer)).await,
            [hop] => match &hop.kit {
                Kit::Socks5 => match self.reach(&hop.server).await {
                    Ok(stream) => Datagrams::socks5(&*self.dialer, hop, stream).await,
                    Err(problem) => Err(problem),
                },
                Kit::Shadowsocks(cryptor) => {
                    Datagrams::shadowsocks(&*self.dialer, cryptor, &hop.server).await
                }
                _ => Err(NetProblem::NoNetwork),
            },
            _ => Err(NetProblem::NoNetwork),
        };
        opened.map_err(|problem| HopProblem { hop: 0, problem })
    }

    /// Connects to a proxy itself. Its address is the person's own, so any will do.
    async fn reach(&self, server: &Target) -> Result<TcpStream, NetProblem> {
        in_time(async {
            let reached = dial::reach(&*self.dialer, server, |_| true).await;
            reached.map_err(Miss::of_server)
        })
        .await
    }
}

/// For what a proxy does by itself. How long it looks for a site is another matter.
async fn in_time<T>(work: impl Future<Output = Result<T, NetProblem>>) -> Result<T, NetProblem> {
    let done = timeout(SERVER_ANSWERS, work).await;
    done.unwrap_or(Err(NetProblem::ServerSilent))
}

impl Ready {
    fn new(hop: Hop) -> Result<Self, BadHop> {
        let password = hop.password.expose();
        hop.proxy.check(password)?;
        let kit = match &hop.proxy.protocol {
            Protocol::Http => Kit::Http,
            Protocol::Https { insecure, .. } => {
                let trust = if *insecure {
                    Trust::Anything
                } else {
                    Trust::System
                };
                Kit::Https(tls::connector(trust)?)
            }
            Protocol::Socks4 => Kit::Socks4,
            Protocol::Socks5 => Kit::Socks5,
            Protocol::Unknown => return Err(BadHop::Unknown),
            Protocol::Shadowsocks { cipher } => {
                Kit::Shadowsocks(Box::new(Cryptor::new(*cipher, password)?))
            }
        };
        let server = Target {
            host: hop.proxy.host.clone(),
            port: hop.proxy.port.get(),
        };
        Ok(Self { hop, server, kit })
    }

    fn login(&self) -> (&str, &str) {
        (&self.hop.proxy.login, self.hop.password.expose())
    }

    /// Asks the proxy at the other end of `stream` for a connection to `next`.
    async fn pass(&self, mut stream: Stream, next: &Target) -> Result<Stream, NetProblem> {
        match &self.kit {
            Kit::Http => http::connect(stream, self.login(), next).await,
            Kit::Https(connector) => {
                let name = match &self.hop.proxy.protocol {
                    Protocol::Https {
                        server_name: Some(name),
                        ..
                    } => name,
                    _ => &self.server.host,
                };
                let wrapped = async {
                    let wrapped = tls::wrap(connector, name, stream).await;
                    wrapped.map_err(|no| match no {
                        NoTls::Certificate => NetProblem::Certificate,
                        NoTls::Other => NetProblem::Tls,
                    })
                };
                let stream = in_time(wrapped).await?;
                http::connect(Box::new(stream), self.login(), next).await
            }
            Kit::Socks4 => {
                socks4::connect(&mut stream, &self.hop.proxy.login, next).await?;
                Ok(stream)
            }
            Kit::Socks5 => {
                in_time(socks5::greet(&mut stream, self.login())).await?;
                socks5::connect(&mut stream, next).await?;
                Ok(stream)
            }
            Kit::Shadowsocks(cryptor) => Ok(cryptor.wrap(stream, next)),
        }
    }
}
