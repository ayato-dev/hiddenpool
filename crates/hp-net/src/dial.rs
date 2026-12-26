//! The only code that opens connections to the network.

use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use futures::StreamExt;
use futures::future::BoxFuture;
use futures::stream::FuturesUnordered;
use hp_domain::host::Host;
use hp_domain::route::NetProblem;
use tokio::net::{TcpStream, UdpSocket};

use crate::Target;

/// How long an address has before the next one is tried as well (RFC 8305).
const HEAD_START: Duration = Duration::from_millis(250);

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
        Box::pin(async move {
            let stream = TcpStream::connect(to).await?;
            stream.set_nodelay(true)?;
            Ok(stream)
        })
    }

    fn datagrams(&self, to: IpAddr) -> BoxFuture<'_, io::Result<UdpSocket>> {
        let any = match to {
            IpAddr::V4(_) => IpAddr::from(Ipv4Addr::UNSPECIFIED),
            IpAddr::V6(_) => IpAddr::from(Ipv6Addr::UNSPECIFIED),
        };
        Box::pin(UdpSocket::bind((any, 0)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Miss {
    NotFound,
    Forbidden,
    Refused,
    Silent,
    NoNetwork,
}

impl Miss {
    /// The site a profile goes to is not reached.
    pub fn of_site(self) -> NetProblem {
        match self {
            Self::NotFound => NetProblem::SiteNotFound,
            Self::Forbidden => NetProblem::Forbidden,
            Self::Refused => NetProblem::SiteRefused,
            Self::Silent => NetProblem::SiteSilent,
            Self::NoNetwork => NetProblem::NoNetwork,
        }
    }

    /// A server on the way there is not reached.
    pub fn of_server(self) -> NetProblem {
        match self {
            Self::NotFound | Self::Forbidden => NetProblem::ServerNotFound,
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

/// The addresses of `host` that `allowed` lets through.
pub async fn addresses(
    dialer: &dyn Dialer,
    host: &Host,
    allowed: fn(IpAddr) -> bool,
) -> Result<Vec<IpAddr>, Miss> {
    let mut found = match host {
        Host::Ip(address) => vec![*address],
        Host::Name(name) => dialer.lookup(name).await.map_err(|_| Miss::NotFound)?,
    };
    if found.is_empty() {
        return Err(Miss::NotFound);
    }
    found.retain(|address| allowed(*address));
    if found.is_empty() {
        Err(Miss::Forbidden)
    } else {
        Ok(found)
    }
}

/// The first address of a server. It is the person's own, so any will do.
pub async fn server(dialer: &dyn Dialer, server: &Target) -> Result<SocketAddr, Miss> {
    let found = addresses(dialer, &server.host, |_| true).await?;
    let first = found.first().ok_or(Miss::NotFound)?;
    Ok((*first, server.port).into())
}

/// Connects to the first address of `target` that answers.
pub async fn reach(
    dialer: &dyn Dialer,
    target: &Target,
    allowed: fn(IpAddr) -> bool,
) -> Result<TcpStream, Miss> {
    let found = addresses(dialer, &target.host, allowed).await?;
    let connect = |ip| dialer.connect((ip, target.port).into());
    race(found, connect).await.map_err(Miss::from)
}

/// Tries the addresses one after another, each with a head start before the next one.
pub async fn race<S, F>(found: Vec<IpAddr>, connect: impl Fn(IpAddr) -> F) -> io::Result<S>
where
    F: Future<Output = io::Result<S>>,
{
    let mut rest = taking_turns(found).into_iter();
    let mut waiting = FuturesUnordered::new();
    let mut failure = io::Error::from(io::ErrorKind::TimedOut);
    loop {
        match rest.next() {
            Some(address) => waiting.push(connect(address)),
            None if waiting.is_empty() => return Err(failure),
            None => {}
        }
        tokio::select! {
            Some(done) = waiting.next() => match done {
                Ok(stream) => return Ok(stream),
                Err(error) => failure = error,
            },
            () = tokio::time::sleep(HEAD_START), if rest.len() > 0 => {}
        }
    }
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
    use super::*;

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
