//! The only code that opens connections to the network.

use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::pin;
use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream::{self, FuturesUnordered, Stream, StreamExt as _};
use hp_domain::host::Host;
use hp_domain::route::NetProblem;
use socket2::{SockRef, TcpKeepalive};
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::sleep;

use crate::Target;
use crate::policy::Closed;

/// How long an address has before the next one is tried as well (RFC 8305).
const HEAD_START: Duration = Duration::from_millis(250);
/// More addresses of one name than this are not tried: a page may give a name of its own thousands
/// of silent ones.
const MOST_TRIED: usize = 8;
/// A connection with nothing to say is asked after this long whether its other end is still
/// there, as browsers do it.
const STILL_THERE: Duration = Duration::from_secs(45);
/// How long the other end has for an answer before it is asked again. The system gives up after
/// about ten times.
const ASKED_AGAIN: Duration = Duration::from_secs(10);

/// Looks names up and opens connections. A route gets it from outside, so a test can see every
/// single use of it.
pub trait Dialer: fmt::Debug + Send + Sync {
    fn lookup<'a>(&'a self, name: &'a str) -> BoxFuture<'a, io::Result<Vec<IpAddr>>>;
    fn connect(&self, to: SocketAddr) -> BoxFuture<'_, io::Result<TcpStream>>;
    /// A datagram socket that can send to addresses like `to`.
    fn datagrams(&self, to: IpAddr) -> BoxFuture<'_, io::Result<UdpSocket>>;
    /// Whether everything from now on would leave from another address than before.
    fn is_gone(&self) -> bool {
        false
    }

    /// Whether everything goes through another program of this computer: a VPN of the system.
    fn is_near(&self) -> bool {
        false
    }
}

/// The network of this computer.
#[derive(Debug, Clone, Copy)]
pub struct System;

impl Dialer for System {
    fn lookup<'a>(&'a self, name: &'a str) -> BoxFuture<'a, io::Result<Vec<IpAddr>>> {
        Box::pin(async move {
            let found = tokio::net::lookup_host((name, 0)).await?;
            Ok(found.map(|address| address.ip()).collect())
        })
    }

    fn connect(&self, to: SocketAddr) -> BoxFuture<'_, io::Result<TcpStream>> {
        Box::pin(async move { prepared(TcpStream::connect(to).await?) })
    }

    fn datagrams(&self, to: IpAddr) -> BoxFuture<'_, io::Result<UdpSocket>> {
        let any = match to {
            IpAddr::V4(_) => IpAddr::from(Ipv4Addr::UNSPECIFIED),
            IpAddr::V6(_) => IpAddr::from(Ipv6Addr::UNSPECIFIED),
        };
        Box::pin(UdpSocket::bind((any, 0)))
    }
}

/// What is written goes at once, and a connection that a router has forgotten or that has died
/// while the computer slept does not hang for ever.
pub fn prepared(stream: TcpStream) -> io::Result<TcpStream> {
    stream.set_nodelay(true)?;
    let questions = TcpKeepalive::new()
        .with_time(STILL_THERE)
        .with_interval(ASKED_AGAIN);
    SockRef::from(&stream).set_tcp_keepalive(&questions)?;
    Ok(stream)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Miss {
    NotFound,
    Closed(Closed),
    Refused,
    Silent,
    NoNetwork,
}

impl Miss {
    /// The site a profile goes to is not reached.
    pub fn of_site(self) -> NetProblem {
        match self {
            Self::NotFound => NetProblem::SiteNotFound,
            Self::Closed(closed) => closed.into(),
            Self::Refused => NetProblem::SiteRefused,
            Self::Silent => NetProblem::SiteSilent,
            Self::NoNetwork => NetProblem::NoNetwork,
        }
    }

    /// A server on the way there is not reached.
    pub fn of_server(self) -> NetProblem {
        match self {
            Self::NotFound | Self::Closed(_) => NetProblem::ServerNotFound,
            Self::Refused => NetProblem::ServerRefused,
            Self::Silent => NetProblem::ServerSilent,
            Self::NoNetwork => NetProblem::NoNetwork,
        }
    }
}

impl From<io::Error> for Miss {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::ConnectionRefused | io::ErrorKind::ConnectionReset => Self::Refused,
            io::ErrorKind::NetworkUnreachable
            | io::ErrorKind::HostUnreachable
            | io::ErrorKind::AddrNotAvailable => Self::NoNetwork,
            _ => Self::Silent,
        }
    }
}

/// Leaves the addresses somebody may go to. A server is the person's own, so any will do: `Ok`.
pub type Sift = fn(Vec<IpAddr>) -> Result<Vec<IpAddr>, Closed>;

/// The addresses of `host` that the `sift` lets through.
pub async fn addresses(dialer: &dyn Dialer, host: &Host, sift: Sift) -> Result<Vec<IpAddr>, Miss> {
    let found = match host {
        Host::Ip(address) => vec![*address],
        Host::Name(name) => dialer.lookup(name).await.map_err(|_| Miss::NotFound)?,
    };
    if found.is_empty() {
        return Err(Miss::NotFound);
    }
    sift(found).map_err(Miss::Closed)
}

/// The first address of a server.
pub async fn server(dialer: &dyn Dialer, server: &Target) -> Result<SocketAddr, Miss> {
    let found = addresses(dialer, &server.host, Ok).await?;
    let first = found.first().ok_or(Miss::NotFound)?;
    Ok((*first, server.port).into())
}

/// Connects to the first address of `target` that answers.
pub async fn reach(dialer: &dyn Dialer, target: &Target, sift: Sift) -> Result<TcpStream, Miss> {
    let found = addresses(dialer, &target.host, sift).await?;
    let connect = |ip| dialer.connect((ip, target.port).into());
    race(found, connect).await.map_err(Miss::from)
}

/// Tries the addresses one after another, each with a head start before the next one.
pub async fn race<S, F>(found: Vec<IpAddr>, connect: impl Fn(IpAddr) -> F) -> io::Result<S>
where
    F: Future<Output = io::Result<S>>,
{
    let mut found = taking_turns(found);
    found.truncate(MOST_TRIED);
    let mut tries = pin!(in_turn(found.into_iter().map(connect), HEAD_START));
    let mut failure = io::Error::from(io::ErrorKind::TimedOut);
    while let Some(done) = tries.next().await {
        match done {
            Ok(stream) => return Ok(stream),
            Err(error) => failure = error,
        }
    }
    Err(failure)
}

/// What each of them comes to, as soon as anybody knows. The next one begins when one has ended,
/// or after a `head_start`.
pub fn in_turn<F: Future>(
    each: impl ExactSizeIterator<Item = F>,
    head_start: Duration,
) -> impl Stream<Item = F::Output> {
    let begun = (each, FuturesUnordered::new());
    stream::unfold(begun, move |(mut each, mut begun)| async move {
        loop {
            begun.extend(each.next());
            tokio::select! {
                Some(done) = begun.next() => return Some((done, (each, begun))),
                () = sleep(head_start), if each.len() > 0 => {}
                else => return None,
            }
        }
    })
}

/// IPv4 and IPv6 in turns, beginning with the kind the system put first.
fn taking_turns(found: Vec<IpAddr>) -> Vec<IpAddr> {
    let six_first = found.first().is_some_and(IpAddr::is_ipv6);
    let (first, second): (Vec<_>, Vec<_>) = found
        .into_iter()
        .partition(|address| address.is_ipv6() == six_first);
    let mut second = second.into_iter();
    let mut turns = Vec::new();
    for address in first {
        turns.push(address);
        turns.extend(second.next());
    }
    turns.extend(second);
    turns
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn a_silent_connection_is_asked_whether_it_is_there() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let stream = System.connect(listener.local_addr().unwrap()).await;
        let stream = stream.unwrap();
        assert!(SockRef::from(&stream).keepalive().unwrap());
        assert!(stream.nodelay().unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn a_name_of_many_silent_addresses_takes_few_connections() {
        let tried = std::cell::Cell::new(0);
        let silent = |_| {
            tried.set(tried.get() + 1);
            std::future::pending::<io::Result<()>>()
        };
        let many = vec![IpAddr::from([198, 51, 100, 1]); 1000];
        let raced = tokio::time::timeout(Duration::from_secs(60), race(many, silent)).await;
        assert!(raced.is_err());
        assert_eq!(tried.get(), MOST_TRIED);
    }

    #[test]
    fn addresses_of_both_kinds_take_turns() {
        let list = |texts: &[&str]| -> Vec<IpAddr> {
            texts.iter().map(|text| text.parse().unwrap()).collect()
        };
        assert_eq!(
            taking_turns(list(&[
                "::1", "::2", "1.1.1.1", "::3", "2.2.2.2", "3.3.3.3", "4.4.4.4"
            ])),
            list(&[
                "::1", "1.1.1.1", "::2", "2.2.2.2", "::3", "3.3.3.3", "4.4.4.4"
            ])
        );
        assert_eq!(taking_turns(list(&["1.1.1.1"])), list(&["1.1.1.1"]));
        assert_eq!(taking_turns(Vec::new()), Vec::<IpAddr>::new());
    }
}
