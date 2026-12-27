//! A way out: straight, or through one proxy after another.

mod datagrams;
mod explore;
mod http;
mod shadowsocks;
mod socks4;
mod socks5;

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use hickory_proto::op::Message;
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
use crate::names::{Names, Network, Silence};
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
pub struct Route(Kind);

/// What can open connections past everything else is held only by the kinds that need it.
enum Kind {
    /// The real address of this computer.
    Straight {
        dialer: Arc<dyn Dialer>,
        /// Begins it anew for every entrance.
        begin: Option<Straight>,
    },
    Tunnel(Arc<Tunnel>),
    Proxies(Arc<Proxies>),
}

impl fmt::Debug for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match &self.0 {
            Kind::Straight { .. } => "Straight",
            Kind::Tunnel(_) => "Tunnel",
            Kind::Proxies(_) => "Proxies",
        })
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
        Self(Kind::Straight {
            dialer,
            begin: None,
        })
    }

    /// Straight to the site, for every entrance from where this computer is when it opens.
    pub fn straight(begin: Straight) -> Self {
        Self(Kind::Straight {
            dialer: begin(),
            begin: Some(begin),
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
        let tunnel = Tunnel::start(written, keys, dialer).await?;
        Ok(Self(Kind::Tunnel(Arc::new(tunnel))))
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
    /// where this computer is now. Which names one of them has asked about the others do not
    /// find out.
    pub fn apart(self: Arc<Self>, listener_id: Uuid) -> Arc<Self> {
        let apart = match &self.0 {
            Kind::Straight { begin, .. } => begin.map(Self::straight),
            Kind::Tunnel(_) => None,
            Kind::Proxies(proxies) => proxies.apart(listener_id).map(Self::from),
        };
        apart.map_or(self, Arc::new)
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
            Kind::Tunnel(tunnel) => tunnel.has_fallen(),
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
        if !self.allows(&target.host) {
            return Err(problem(NetProblem::Forbidden));
        }
        if self.has_moved() {
            return Err(problem(NetProblem::Moved));
        }
        match &self.0 {
            Kind::Straight { dialer, .. } => {
                match dial::reach(&**dialer, target, policy::allows_address).await {
                    Ok(stream) => Ok(Box::new(stream)),
                    Err(miss) => Err(problem(miss.of_site())),
                }
            }
            Kind::Tunnel(tunnel) => tunnel.connect(target).await.map_err(problem),
            Kind::Proxies(proxies) => proxies.connect(target).await,
        }
    }

    fn proxies(&self) -> Option<&Proxies> {
        match &self.0 {
            Kind::Proxies(proxies) => Some(proxies),
            Kind::Straight { .. } | Kind::Tunnel(_) => None,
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
            Kind::Tunnel(_) => false,
            Kind::Proxies(proxies) => proxies.program.is_none() && proxies.are_all_near(),
        }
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

    /// Whether datagrams may go this way at all. Whether the proxy lets them through shows
    /// only a check.
    pub fn carries_datagrams(&self) -> bool {
        match &self.0 {
            Kind::Straight { .. } | Kind::Tunnel(_) => true,
            Kind::Proxies(proxies) => match &*proxies.hops {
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
            Kind::Tunnel(tunnel) => tunnel.datagrams().map(Datagrams::Tunnel),
            Kind::Proxies(proxies) => Datagrams::beyond(proxies).await,
        };
        opened.map_err(|problem| HopProblem { hop: 0, problem })
    }
}

/// One proxy after another.
pub(crate) struct Proxies {
    dialer: Arc<dyn Dialer>,
    hops: Arc<[Ready]>,
    program: Option<Inner>,
    /// Where the last proxy looks names up here: on this computer or in its home network. What
    /// the rest of the world knows of them.
    names: Option<Names>,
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
        Self(Kind::Proxies(Arc::new(proxies)))
    }
}

impl Proxies {
    fn outside(hops: Vec<Ready>, dialer: Arc<dyn Dialer>) -> Self {
        let mut outside = Self {
            dialer,
            hops: hops.into(),
            program: None,
            names: None,
        };
        outside.names = outside.are_all_near().then(|| Names::new(Vec::new()));
        outside
    }

    /// Whether every proxy is a program of this computer or of the home network.
    fn are_all_near(&self) -> bool {
        self.hops.iter().all(|ready| ready.hop.proxy.is_near())
    }

    fn inside(program: Inner, hop: Ready, dialer: Arc<dyn Dialer>) -> Self {
        Self {
            dialer,
            hops: [hop].into(),
            program: Some(program),
            names: None,
        }
    }

    /// See [`Route::apart`]. `None`: one way is good for all.
    fn apart(&self, listener_id: Uuid) -> Option<Self> {
        let dialer = Arc::clone(&self.dialer);
        if self.names.is_some() {
            return Some(Self {
                dialer,
                hops: Arc::clone(&self.hops),
                program: None,
                names: Some(Names::new(Vec::new())),
            });
        }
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
        Some(Self::inside(program, hop, dialer))
    }

    fn is_tor(&self) -> bool {
        let program = self.program.as_ref();
        program.is_some_and(|inner| inner.trodden.is_some())
    }

    async fn connect(&self, target: &Target) -> Result<Stream, HopProblem> {
        if !self.leads_out(&target.host).await {
            let problem = NetProblem::Forbidden;
            return Err(HopProblem { hop: 0, problem });
        }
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

    /// Whether `host` is somewhere in the internet. A proxy of this computer looks a name up
    /// here, where it may lead to a program beside it or to the router, and nobody would judge
    /// the address. So the name is asked about first, through the same proxy.
    async fn leads_out(&self, host: &Host) -> bool {
        let (Some(names), Host::Name(name)) = (&self.names, host) else {
            return true;
        };
        match names.ask(self, name, true).await {
            Ok(found) => !found.is_empty() && found.into_iter().all(policy::allows_address),
            Err(Silence::OfOne) => false,
            // Otherwise no page at all would open here.
            Err(Silence::OfAll) => true,
        }
    }

    /// A connection to `target` from the last proxy, or from here when there are none yet.
    /// `target` may be another proxy, so nobody judges it.
    async fn beyond(&self, target: &Target) -> Result<Stream, HopProblem> {
        beyond(&*self.dialer, &self.hops, target).await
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
        let reached = dial::reach(dialer, server, |_| true).await;
        reached.map_err(Miss::of_server)
    })
    .await
}

/// The network behind the last proxy.
impl Network for Proxies {
    fn write<'a>(
        &'a self,
        _: SocketAddr,
        _: u16,
        _: &'a [u8],
    ) -> BoxFuture<'a, io::Result<Message>> {
        // Not every proxy carries datagrams, and the services are asked without them.
        Box::pin(async { Err(io::ErrorKind::Unsupported.into()) })
    }

    fn call(&self, server: SocketAddr) -> BoxFuture<'_, io::Result<Stream>> {
        Box::pin(async move {
            let stream = self.beyond(&server.into()).await;
            stream.map_err(|_| io::ErrorKind::NetworkUnreachable.into())
        })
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

#[cfg(all(test, feature = "test-support"))]
#[allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]
mod tests {
    use super::*;
    use crate::names::tests::{HOME, NOBODY, service};
    use crate::tls::Trust;
    use crate::world::{Kind as Proxy, NAME_SERVICES, Outside, SITE, Spy, hop, proxy};

    fn site(name: &str) -> Target {
        Target {
            host: name.parse().unwrap(),
            port: 443,
        }
    }

    /// A way through a proxy of this computer, which knows every name.
    async fn near(outside: &Outside) -> Proxies {
        for name in [HOME, NOBODY] {
            outside.names(name, outside.address_of(SITE));
        }
        let server = proxy(outside, Proxy::Socks5, "", "").await;
        let hop = Ready::new(hop(Proxy::Socks5, server, "", "")).unwrap();
        let service = SocketAddr::new(NAME_SERVICES[0].parse().unwrap(), 443);
        let names = Names::of(vec![("dns.test".to_owned(), service)], Trust::Anything);
        Proxies {
            names: Some(names),
            ..Proxies::outside(vec![hop], Arc::new(Spy::default()))
        }
    }

    #[tokio::test]
    async fn a_name_that_leads_home_is_closed_behind_a_proxy_of_this_computer() {
        let outside = Outside::with_a_site().await;
        let (service, _works) = service().await;
        outside.names(NAME_SERVICES[0], service);
        let route = Route::from(near(&outside).await);
        assert!(route.connect(&site(SITE)).await.is_ok());
        for name in [HOME, NOBODY] {
            let refused = route.connect(&site(name)).await;
            let refused = refused.map(|_| ()).unwrap_err().problem;
            assert_eq!(refused, NetProblem::Forbidden, "{name}");
        }
        let datagrams = route.datagrams().await.unwrap();
        assert_eq!(datagrams.find(&site(SITE)).await, Some(site(SITE)));
        assert_eq!(datagrams.find(&site(HOME)).await, None);
    }

    /// Otherwise no page would open where the public services are closed.
    #[tokio::test]
    async fn where_nobody_tells_names_the_proxy_is_believed() {
        let outside = Outside::with_a_site().await;
        let route = Route::from(near(&outside).await);
        assert!(route.connect(&site(SITE)).await.is_ok());
    }

    #[tokio::test]
    async fn only_a_proxy_of_this_computer_is_asked_about_names() {
        let hops = |hosts: &[&str]| {
            let hop = |host: &&str| crate::world::named_hop(Proxy::Socks5, host, 1080, "", "");
            let hops = hosts.iter().map(hop).collect();
            Route::through(hops, Arc::new(Spy::default())).unwrap()
        };
        let looks_here = |hosts: &[&str]| hops(hosts).proxies().unwrap().names.is_some();
        assert!(looks_here(&["127.0.0.1"]));
        assert!(looks_here(&["192.168.1.1", "localhost"]));
        assert!(!looks_here(&["proxy.example.com"]));
        // The last one looks the names up, and it is somewhere else.
        assert!(!looks_here(&["127.0.0.1", "proxy.example.com"]));
    }
}
