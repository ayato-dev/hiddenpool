//! A way out: straight, or through one proxy after another.

mod datagrams;
mod explore;
mod http;
mod shadowsocks;
mod socks4;
mod socks5;

use std::fmt;
use std::io;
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
use crate::Target;
use crate::dial::{self, Dialer, Miss};
use crate::policy::{self, Closed};
use crate::program::{Program, tor, xray};
use crate::slip::Slips;
use crate::tls::{self, NoTls, Trust};
use crate::tunnel::Tunnel;

/// How long the first proxy has to answer a connection.
const SERVER_ANSWERS: Duration = Duration::from_secs(8);
/// How long the others wait in Tor for the first connection.
const FOLLOWS: Duration = Duration::from_secs(5);

/// Gives the straight way of one entrance. It may keep to what this computer is at that moment. It
/// is told whether it goes past the filters of the provider.
pub type Straight = Arc<dyn Fn(bool) -> Arc<dyn Dialer> + Send + Sync>;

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
pub struct Route(Kind);

/// What can open connections past everything else is held only by the kinds that need it.
enum Kind {
    /// The real address of this computer.
    Straight {
        dialer: Arc<dyn Dialer>,
        /// Begins it anew for every entrance.
        begin: Straight,
        /// Goes past the filters of the provider.
        slips: Option<Arc<Slips>>,
    },
    Tunnel {
        tunnel: Arc<Tunnel>,
        has_six: bool,
    },
    Proxies(Proxies),
}

impl fmt::Debug for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match &self.0 {
            Kind::Straight { .. } => "Straight",
            Kind::Tunnel { .. } => "Tunnel",
            Kind::Proxies(_) => "Proxies",
        })
    }
}

/// Another connection to the same site, unless the computer has moved meanwhile.
async fn reach_again(dialer: Arc<dyn Dialer>, target: Target) -> io::Result<TcpStream> {
    if dialer.is_gone() {
        return Err(io::ErrorKind::AddrNotAvailable.into());
    }
    let reached = dial::reach(&*dialer, &target, policy::sift).await;
    reached.map_err(|_| io::ErrorKind::HostUnreachable.into())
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
    /// Straight to the site, for every entrance from where this computer is when it opens.
    /// `slips`: goes past the filters of the provider.
    pub fn straight(begin: Straight, slips: Option<Arc<Slips>>) -> Self {
        Self(Kind::Straight {
            dialer: begin(slips.is_some()),
            begin,
            slips,
        })
    }

    /// This computer goes online from elsewhere now, and nothing goes this way any more.
    pub fn has_moved(&self) -> bool {
        matches!(&self.0, Kind::Straight { dialer, .. } if dialer.is_gone())
    }

    /// Through a VPN. Waits until its server has answered.
    pub async fn tunnel(
        written: tunnel::Tunnel,
        keys: &TunnelKeys,
        dialer: Arc<dyn Dialer>,
    ) -> Result<Self, NetProblem> {
        let tunnel = Arc::new(Tunnel::start(written, keys, dialer).await?);
        let has_six = true;
        Ok(Self(Kind::Tunnel { tunnel, has_six }))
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
        if server.is_open() {
            return Err(NetProblem::Open);
        }
        let started = Program::start(path, avoid, |door| Ok(xray::start(server, keys, door)));
        let (program, hop) = started.await?;
        Self::behind(Inner::xray(program), hop, dialer)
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
        Self::behind(Inner::tor(Arc::new(program)), hop, dialer)
    }

    fn behind(program: Inner, hop: Hop, dialer: Arc<dyn Dialer>) -> Result<Self, NetProblem> {
        let hop = Ready::new(hop).map_err(|_| NetProblem::ProgramFailed)?;
        Ok(Proxies::inside(program, hop, dialer).into())
    }

    /// The same way for the profile behind one entrance. Tor gives each of them an address of
    /// its own, so that sites do not see that they belong together. The straight way begins
    /// where this computer is now.
    pub fn apart(self: Arc<Self>, listener_id: Uuid) -> Arc<Self> {
        let apart = match &self.0 {
            Kind::Straight { begin, slips, .. } => {
                Some(Self::straight(Arc::clone(begin), slips.clone()))
            }
            Kind::Tunnel { .. } => None,
            Kind::Proxies(proxies) => proxies.apart(listener_id).map(Self::from),
        };
        apart.map_or(self, Arc::new)
    }

    /// The same way without IPv6, where that is for us to say: a proxy takes any address of a name
    /// it likes.
    pub fn without_ipv6(self: Arc<Self>) -> Arc<Self> {
        match &self.0 {
            Kind::Tunnel { tunnel, .. } => Arc::new(Self(Kind::Tunnel {
                tunnel: Arc::clone(tunnel),
                has_six: false,
            })),
            Kind::Straight { .. } | Kind::Proxies(_) => self,
        }
    }

    /// Whether a page may go to `host` this way.
    pub(crate) fn judge(&self, host: &Host) -> Result<(), Closed> {
        policy::judge(host).or_else(|closed| {
            let is_inside = self.is_tor() && policy::is_onion(host);
            if is_inside { Ok(()) } else { Err(closed) }
        })
    }

    /// Through the proxies, the first one first.
    pub fn through(hops: Vec<Hop>, dialer: Arc<dyn Dialer>) -> Result<Self, BadHop> {
        if hops.is_empty() {
            return Err(BadHop::None);
        }
        let hops = hops.into_iter().map(Ready::new).collect::<Result<_, _>>()?;
        Ok(Proxies::outside(hops, dialer).into())
    }

    /// The port of the program that is a part of this way.
    pub fn inner_port(&self) -> Option<u16> {
        let proxies = self.proxies().filter(|proxies| proxies.program.is_some())?;
        proxies.hops.first().map(|ready| ready.server.port)
    }

    /// Nothing goes through any more, and nothing will.
    pub fn has_fallen(&self) -> bool {
        match &self.0 {
            Kind::Straight { .. } => false,
            Kind::Tunnel { tunnel, .. } => tunnel.has_fallen(),
            Kind::Proxies(proxies) => {
                let program = proxies.program.as_ref();
                program.is_some_and(|inner| inner.program.has_ended())
            }
        }
    }

    /// What it means when nothing at all comes through. Xray does not say that its server is
    /// silent: every site seems to be.
    pub(crate) fn told(&self, trouble: HopProblem) -> HopProblem {
        match self.proxies().and_then(|proxies| proxies.program.as_ref()) {
            Some(inner) if inner.trodden.is_none() && !inner.program.has_ended() => HopProblem {
                hop: 0,
                problem: NetProblem::ServerSilent,
            },
            _ => trouble,
        }
    }

    /// Opens a connection to `target`.
    pub async fn connect(&self, target: &Target) -> Result<Stream, HopProblem> {
        let problem = |problem| HopProblem { hop: 0, problem };
        self.judge(&target.host)
            .map_err(|closed| problem(closed.into()))?;
        if self.has_moved() {
            return Err(problem(NetProblem::Moved));
        }
        match &self.0 {
            Kind::Straight { dialer, slips, .. } => {
                let reached = dial::reach(&**dialer, target, policy::sift).await;
                let site = reached.map_err(|miss| problem(miss.of_site()))?;
                // A VPN of the computer has no filter of the provider behind it.
                let slips = slips.as_ref().filter(|_| !dialer.is_near());
                let (Some(slips), Host::Name(name)) = (slips, &target.host) else {
                    return Ok(Box::new(site));
                };
                let (dialer, target) = (Arc::clone(dialer), target.clone());
                let again = move || reach_again(Arc::clone(&dialer), target.clone());
                Ok(Box::new(Arc::clone(slips).slip(name.clone(), site, again)))
            }
            Kind::Tunnel { tunnel, has_six } => {
                tunnel.connect(target, *has_six).await.map_err(problem)
            }
            Kind::Proxies(proxies) => proxies.connect(target).await,
        }
    }

    fn proxies(&self) -> Option<&Proxies> {
        match &self.0 {
            Kind::Proxies(proxies) => Some(proxies),
            Kind::Straight { .. } | Kind::Tunnel { .. } => None,
        }
    }

    pub(crate) fn is_tor(&self) -> bool {
        self.proxies().is_some_and(Proxies::is_tor)
    }

    /// Whether the way is only another program of this computer or of the home network, which is
    /// switched on and off by hand. Behind such a one a proxy elsewhere still hides everything,
    /// and our own programs go nowhere without their server.
    pub fn is_near(&self) -> bool {
        match &self.0 {
            Kind::Straight { dialer, .. } => dialer.is_near(),
            Kind::Tunnel { .. } => false,
            Kind::Proxies(proxies) => proxies.is_near(),
        }
    }

    /// The straight way past the filters of the provider, whether this one goes there or not. Any
    /// other way stays as it is.
    pub fn past_filters(self: Arc<Self>) -> Arc<Self> {
        match &self.0 {
            Kind::Straight { begin, .. } => {
                Arc::new(Self::straight(Arc::clone(begin), Some(Arc::default())))
            }
            Kind::Tunnel { .. } | Kind::Proxies(_) => self,
        }
    }

    /// Whether the site `name` has opened only with a trick.
    pub(crate) fn has_slipped(&self, name: &str) -> bool {
        match &self.0 {
            Kind::Straight { slips, .. } => {
                let slips = slips.as_ref();
                slips.is_some_and(|slips| slips.helps(name).is_some())
            }
            Kind::Tunnel { .. } | Kind::Proxies(_) => false,
        }
    }

    /// Whether whoever is spoken to this way sees the address of this computer.
    pub(crate) fn shows_computer(&self) -> bool {
        matches!(self.0, Kind::Straight { .. }) && !self.is_near()
    }

    /// The proxy that is to blame when it takes every connection and none leads anywhere.
    pub(crate) fn silent(&self) -> Option<HopProblem> {
        let hop = self.proxies()?.hops.len().checked_sub(1)?;
        let problem = NetProblem::ServerSilent;
        Some(HopProblem { hop, problem })
    }

    /// Whether the way may come out elsewhere without any proxy breaking off: past a program that
    /// was switched off, or past the VPN of the computer.
    pub fn may_lead_elsewhere(&self) -> bool {
        matches!(self.0, Kind::Straight { .. }) || self.is_near()
    }

    /// Whether the last proxy looks names up here: on this computer or in its home network.
    pub(crate) fn looks_names_up_here(&self) -> bool {
        self.proxies().is_some_and(Proxies::is_near)
    }

    /// Whether datagrams may go this way at all. Whether the proxy lets them through shows
    /// only a check.
    pub fn carries_datagrams(&self) -> bool {
        match &self.0 {
            Kind::Straight { .. } | Kind::Tunnel { .. } => true,
            Kind::Proxies(proxies) => match &proxies.hops[..] {
                [hop] => !proxies.is_tor() && matches!(hop.kit, Kit::Socks5 | Kit::Shadowsocks(_)),
                _ => false,
            },
        }
    }

    /// Opens a place to send datagrams from, one for every association.
    pub(crate) async fn datagrams(&self) -> Result<Datagrams, HopProblem> {
        let opened = match &self.0 {
            Kind::Straight { .. } if self.has_moved() => Err(NetProblem::Moved),
            Kind::Straight { dialer, .. } => Datagrams::direct(Arc::clone(dialer)).await,
            Kind::Tunnel { tunnel, has_six } => tunnel.datagrams(*has_six).map(Datagrams::Tunnel),
            Kind::Proxies(proxies) => proxies.datagrams().await,
        };
        opened.map_err(|problem| HopProblem { hop: 0, problem })
    }
}

/// One proxy after another.
struct Proxies {
    dialer: Arc<dyn Dialer>,
    hops: Vec<Ready>,
    program: Option<Inner>,
}

/// Our own program, the only hop of its way.
struct Inner {
    program: Arc<Program>,
    /// Only in Tor: whether somebody has been through already. Connections that begin together
    /// get circuits, and so addresses, of their own; those that come later follow the first.
    trodden: Option<Mutex<bool>>,
}

impl Inner {
    fn xray(program: Program) -> Self {
        Self {
            program: Arc::new(program),
            trodden: None,
        }
    }

    fn tor(program: Arc<Program>) -> Self {
        Self {
            program,
            trodden: Some(Mutex::new(false)),
        }
    }
}

impl From<Proxies> for Route {
    fn from(proxies: Proxies) -> Self {
        Self(Kind::Proxies(proxies))
    }
}

impl Proxies {
    fn outside(hops: Vec<Ready>, dialer: Arc<dyn Dialer>) -> Self {
        Self {
            dialer,
            hops,
            program: None,
        }
    }

    /// Whether it is only other programs of this computer or of its home network.
    fn is_near(&self) -> bool {
        let is_near = |ready: &Ready| ready.hop.proxy.is_near();
        self.program.is_none() && self.hops.iter().all(is_near)
    }

    fn inside(program: Inner, hop: Ready, dialer: Arc<dyn Dialer>) -> Self {
        Self {
            dialer,
            hops: vec![hop],
            program: Some(program),
        }
    }

    /// See [`Route::apart`]. `None`: one way is good for all.
    fn apart(&self, listener_id: Uuid) -> Option<Self> {
        let inner = self.program.as_ref().filter(|_| self.is_tor())?;
        let hop = &self.hops.first()?.hop;
        let mut proxy = hop.proxy.clone();
        proxy.login = listener_id.simple().to_string();
        let hop = Hop {
            proxy,
            password: Secret::new(hop.password.expose().clone()),
        };
        // The same hop has been good a moment ago.
        let hop = Ready::new(hop).ok()?;
        let program = Inner::tor(Arc::clone(&inner.program));
        Some(Self::inside(program, hop, Arc::clone(&self.dialer)))
    }

    fn is_tor(&self) -> bool {
        let program = self.program.as_ref();
        program.is_some_and(|inner| inner.trodden.is_some())
    }

    async fn connect(&self, target: &Target) -> Result<Stream, HopProblem> {
        let trodden = self.program.as_ref().and_then(|it| it.trodden.as_ref());
        let Some(trodden) = trodden else {
            return self.beyond(target).await;
        };
        // The first may be on its way to a site that is not there.
        let Ok(mut trodden) = timeout(FOLLOWS, trodden.lock()).await else {
            return self.beyond(target).await;
        };
        if *trodden {
            drop(trodden);
            return self.beyond(target).await;
        }
        let first = self.beyond(target).await;
        *trodden = first.is_ok();
        first
    }

    /// A connection to `target` from the last proxy, or from here when there are none yet.
    /// `target` may be another proxy, so nobody judges it.
    async fn beyond(&self, target: &Target) -> Result<Stream, HopProblem> {
        beyond(&*self.dialer, &self.hops, target).await
    }

    async fn datagrams(&self) -> Result<Datagrams, NetProblem> {
        let [hop] = &self.hops[..] else {
            return Err(NetProblem::NoNetwork);
        };
        let dialer = &*self.dialer;
        match &hop.kit {
            Kit::Socks5 => Datagrams::socks5(dialer, hop, reach(dialer, &hop.server).await?).await,
            Kit::Shadowsocks(cryptor) => Datagrams::shadowsocks(dialer, cryptor, &hop.server).await,
            Kit::Http | Kit::Https(_) | Kit::Socks4 => Err(NetProblem::NoNetwork),
        }
    }
}

/// See [`Proxies::beyond`].
async fn beyond(
    dialer: &dyn Dialer,
    hops: &[Ready],
    target: &Target,
) -> Result<Stream, HopProblem> {
    let at = |hop| move |problem| HopProblem { hop, problem };
    let first = hops.first().map_or(target, |first| &first.server);
    let mut stream: Stream = Box::new(reach(dialer, first).await.map_err(at(0))?);
    for (number, hop) in hops.iter().enumerate() {
        let next = hops.get(number + 1).map_or(target, |next| &next.server);
        stream = hop.pass(stream, next).await.map_err(at(number))?;
    }
    Ok(stream)
}

/// Connects to a proxy itself. Its address is the person's own, so any will do.
async fn reach(dialer: &dyn Dialer, server: &Target) -> Result<TcpStream, NetProblem> {
    in_time(async {
        let reached = dial::reach(dialer, server, Ok).await;
        reached.map_err(Miss::of_server)
    })
    .await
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
