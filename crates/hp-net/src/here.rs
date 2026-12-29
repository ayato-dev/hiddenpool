//! The straight way of one profile: from the address this computer has now, and from no other.
//!
//! A VPN of the computer that breaks off takes its address with it. The next connection would
//! go past it and show sites the real one, so there is no next connection. Names of sites are
//! asked about by the same way, never of the system (see [`crate::names`]).

use std::io;
use std::net::{IpAddr, SocketAddr, UdpSocket as StdUdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use hp_platform::sync::lock;
use tokio::net::{TcpSocket, TcpStream, UdpSocket};

use hp_platform::net::{own_ipv4, own_ipv6};

use crate::Straight;
use crate::dial::{Dialer, System, prepared};
use crate::names::Names;

/// How long an answer of the system about our address is good for.
const FRESH: Duration = Duration::from_millis(200);

#[derive(Debug)]
pub struct Here {
    four: Option<IpAddr>,
    /// Not every computer has IPv6.
    six: Option<IpAddr>,
    /// The address belongs to a VPN and to no network card.
    is_near: bool,
    seen: Mutex<Seen>,
    names: Names,
}

/// The straight way of this computer.
pub fn straight() -> Straight {
    Arc::new(|is_filtered| Arc::new(Here::now(is_filtered)))
}

#[derive(Debug, Clone, Copy)]
enum Seen {
    /// The address was there at that moment.
    At(Instant),
    /// It does not come back: the same one may belong to another VPN by then.
    Gone,
}

impl Here {
    /// Sends nothing: the system only tells where it would send from. `is_filtered`: the provider
    /// may keep sites back.
    pub fn now(is_filtered: bool) -> Self {
        let (four, six) = (own_ipv4(), own_ipv6());
        // Many a VPN carries only IPv4, and IPv6 goes past it from the real address.
        let goes_along =
            |six: &IpAddr| four.is_none_or(|four| hp_platform::net::share_adapter(four, *six));
        let here = Self::at(four, six.filter(goes_along));
        if here.is_near || !is_filtered {
            return here;
        }
        let names = Names::past_filters(four.map_or_else(Vec::new, hp_platform::net::name_servers));
        Self { names, ..here }
    }

    fn at(four: Option<IpAddr>, six: Option<IpAddr>) -> Self {
        Self {
            four,
            six,
            is_near: four.or(six).is_some_and(hp_platform::net::is_virtual),
            seen: Mutex::new(Seen::At(Instant::now())),
            names: Names::new(four.map_or_else(Vec::new, hp_platform::net::name_servers)),
        }
    }

    /// Whether the address of the beginning is lost, or is not the one the computer goes online
    /// from any more.
    fn is_over(&self) -> bool {
        // The system may also be out of files or of ports, and that is no news about an address.
        let is_lost = |ip| {
            let bound = StdUdpSocket::bind((ip, 0));
            bound.is_err_and(|error| error.kind() == io::ErrorKind::AddrNotAvailable)
        };
        let now = own_ipv4();
        let Some(four) = self.four else {
            // Without any address the profile has begun offline, and nobody knows its place.
            return now.is_some() || self.six.is_none_or(is_lost);
        };
        // A cable beside Wi-Fi changes nothing, but a VPN does, whether it comes or goes.
        let is_by_vpn = |now| now != four && (self.is_near || hp_platform::net::is_virtual(now));
        is_lost(four) || now.is_some_and(is_by_vpn)
    }

    fn own(&self, to: IpAddr) -> io::Result<SocketAddr> {
        let own = if to.is_ipv4() { self.four } else { self.six };
        let own = own.ok_or(io::ErrorKind::NetworkUnreachable)?;
        Ok((own, 0).into())
    }
}

impl Dialer for Here {
    fn lookup<'a>(&'a self, name: &'a str) -> BoxFuture<'a, io::Result<Vec<IpAddr>>> {
        let has_six = self.six.is_some();
        let system = (!self.is_near && !self.is_gone()).then_some(&System as &dyn Dialer);
        Box::pin(self.names.look_up(self, name, has_six, system))
    }

    fn connect(&self, to: SocketAddr) -> BoxFuture<'_, io::Result<TcpStream>> {
        Box::pin(async move {
            let socket = if to.is_ipv4() {
                TcpSocket::new_v4()
            } else {
                TcpSocket::new_v6()
            }?;
            socket.bind(self.own(to.ip())?)?;
            prepared(socket.connect(to).await?)
        })
    }

    fn datagrams(&self, to: IpAddr) -> BoxFuture<'_, io::Result<UdpSocket>> {
        Box::pin(async move { UdpSocket::bind(self.own(to)?).await })
    }

    fn is_near(&self) -> bool {
        self.is_near
    }

    fn is_gone(&self) -> bool {
        let mut seen = lock(&self.seen);
        match *seen {
            Seen::Gone => return true,
            Seen::At(moment) if moment.elapsed() < FRESH => return false,
            Seen::At(_) => {}
        }
        *seen = if self.is_over() {
            Seen::Gone
        } else {
            Seen::At(Instant::now())
        };
        matches!(*seen, Seen::Gone)
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use tokio::net::TcpListener;

    use super::*;

    const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    #[tokio::test]
    async fn everything_leaves_from_the_address_of_the_beginning() {
        let own = own_ipv4().unwrap_or(LOOPBACK);
        let here = Here::at(Some(own), None);
        let listener = TcpListener::bind((own, 0)).await.unwrap();
        let (stream, accepted) = tokio::join!(
            here.connect(listener.local_addr().unwrap()),
            listener.accept()
        );
        let stream = stream.unwrap();
        assert_eq!(stream.local_addr().unwrap(), accepted.unwrap().1);
        assert!(socket2::SockRef::from(&stream).keepalive().unwrap());
        let datagrams = here.datagrams(own).await.unwrap();
        assert_eq!(datagrams.local_addr().unwrap().ip(), own);
        assert!(here.connect("[::1]:9".parse().unwrap()).await.is_err());
        tokio::time::sleep(FRESH).await;
        assert!(!here.is_gone());
    }

    #[tokio::test]
    async fn an_address_that_is_gone_is_gone_for_good() {
        // Nobody has it: it is kept for examples.
        let here = Here::at(Some([192, 0, 2, 50].into()), None);
        assert!(!here.is_gone(), "it has been there a moment ago");
        tokio::time::sleep(FRESH).await;
        assert!(here.is_gone());
        assert!(here.connect((LOOPBACK, 9).into()).await.is_err());
        *here.seen.lock().unwrap() = Seen::Gone;
        assert!(here.is_gone());
        let offline = Here::at(None, None);
        tokio::time::sleep(FRESH).await;
        assert!(offline.is_gone());
    }

    #[tokio::test]
    #[ignore = "asks the real internet"]
    async fn this_computer_goes_online_from_its_own_address() {
        use hp_domain::route::DatagramCheck;

        use crate::check::{Depth, Services, check};

        let route = crate::Route::straight(straight(), None);
        let report = check(&route, &Services::default().own, Depth::LAUNCH, 0).await;
        assert!(report.ip().is_some(), "{:?}", report.problem);
        assert_ne!(report.datagrams, DatagramCheck::No);
        assert!(!route.has_moved());
    }
}
