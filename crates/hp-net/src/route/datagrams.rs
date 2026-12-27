//! Datagrams on their way out, one set of sockets for every association.

use std::future::{pending, ready};
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use hp_domain::host::Host;
use hp_domain::route::NetProblem;
use tokio::io::AsyncReadExt;
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::sleep;

use super::shadowsocks::Sealed;
use super::{Kit, Proxies, Ready, in_time, reach, socks5};
use crate::address;
use crate::dial::{self, Dialer, Miss};
use crate::{Stream, Target, policy, tunnel};

/// Windows reports a refused datagram as an error of the next read, so an error does not end
/// an association. The pause keeps a broken socket from taking a whole processor.
const AFTER_ERROR: Duration = Duration::from_millis(10);

pub enum Datagrams {
    Direct {
        dialer: Arc<dyn Dialer>,
        four: UdpSocket,
        /// Not every computer has IPv6.
        six: Option<UdpSocket>,
    },
    Socks5 {
        socket: UdpSocket,
        /// The proxy forgets the association when this connection closes.
        control: Stream,
        way: Arc<Proxies>,
    },
    Shadowsocks {
        sealed: Box<Sealed>,
        way: Arc<Proxies>,
    },
    Tunnel(tunnel::Datagrams),
    /// A network that carries none: they are lost without a word.
    Nowhere,
}

impl Datagrams {
    pub(super) async fn direct(dialer: Arc<dyn Dialer>) -> Result<Self, NetProblem> {
        let four = dialer.datagrams(Ipv4Addr::UNSPECIFIED.into()).await;
        let four = four.map_err(|_| NetProblem::NoNetwork)?;
        let six = dialer.datagrams(Ipv6Addr::UNSPECIFIED.into()).await.ok();
        Ok(Self::Direct { dialer, four, six })
    }

    /// Through the only proxy of the `way`: no chain carries them.
    pub(super) async fn beyond(way: &Arc<Proxies>) -> Result<Self, NetProblem> {
        let [hop] = &*way.hops else {
            return Err(NetProblem::NoNetwork);
        };
        let (dialer, way) = (&*way.dialer, Arc::clone(way));
        match &hop.kit {
            Kit::Socks5 => {
                let control = reach(dialer, &hop.server).await?;
                let (socket, control) = associated(dialer, hop, control).await?;
                Ok(Self::Socks5 {
                    socket,
                    control,
                    way,
                })
            }
            Kit::Shadowsocks(cryptor) => {
                let server = dial::server(dialer, &hop.server).await;
                let socket = connected(dialer, server.map_err(Miss::of_server)?).await?;
                let sealed = Box::new(cryptor.datagrams(socket));
                Ok(Self::Shadowsocks { sealed, way })
            }
            Kit::Http | Kit::Https(_) | Kit::Socks4 => Err(NetProblem::NoNetwork),
        }
    }

    /// Where `target` is, to be asked before [`Self::send`]. A proxy looks names up by itself, if
    /// they lead anywhere but home. It may take a while, and nothing else has to wait for it.
    pub fn find(&self, target: &Target) -> BoxFuture<'static, Option<Target>> {
        let Target { host, port } = target.clone();
        let at = move |ip| Target {
            host: Host::Ip(ip),
            port,
        };
        match self {
            Self::Direct { dialer, six, .. } => {
                let (dialer, has_six) = (Arc::clone(dialer), six.is_some());
                Box::pin(async move {
                    if dialer.is_gone() {
                        return None;
                    }
                    let found = dial::addresses(&*dialer, &host, policy::allows_address).await;
                    let mut found = found.ok()?.into_iter();
                    found.find(|ip| ip.is_ipv4() || has_six).map(at)
                })
            }
            Self::Tunnel(tunnel) => {
                let found = tunnel.find(host);
                Box::pin(async move { found.await.map(at) })
            }
            Self::Socks5 { way, .. } | Self::Shadowsocks { way, .. } => {
                let way = Arc::clone(way);
                Box::pin(async move {
                    let leads_out = way.leads_out(&host).await;
                    leads_out.then_some(Target { host, port })
                })
            }
            Self::Nowhere => Box::pin(ready(None)),
        }
    }

    /// Sends `data` to a `target` that has been found. A datagram that cannot be sent is lost,
    /// as datagrams are.
    pub async fn send(&mut self, target: &Target, data: &[u8]) {
        let sent = match self {
            Self::Direct { dialer, four, six } => {
                let socket = match target.host {
                    _ if dialer.is_gone() => None,
                    Host::Ip(ip) if ip.is_ipv4() => Some((&*four, ip)),
                    Host::Ip(ip) => six.as_ref().map(|six| (six, ip)),
                    Host::Name(_) => None,
                };
                match socket {
                    Some((socket, ip)) => socket.send_to(data, (ip, target.port)).await.map(|_| ()),
                    None => Ok(()),
                }
            }
            Self::Socks5 { socket, .. } => {
                let mut packet = vec![0; 3];
                address::put(&mut packet, target);
                packet.extend(data);
                socket.send(&packet).await.map(|_| ())
            }
            Self::Shadowsocks { sealed, .. } => sealed.send(target, data).await,
            Self::Tunnel(tunnel) => {
                if let Host::Ip(ip) = target.host {
                    tunnel.send(SocketAddr::new(ip, target.port), data);
                }
                Ok(())
            }
            Self::Nowhere => Ok(()),
        };
        if let Err(error) = sent {
            tracing::debug!(kind = ?error.kind(), "a datagram was not sent");
        }
    }

    /// Waits for the next datagram: who sent it and what is in `buffer`. An error means that
    /// the way is gone.
    pub async fn receive<'a>(
        &mut self,
        buffer: &'a mut [u8],
    ) -> Result<(Target, &'a [u8]), NetProblem> {
        match self {
            Self::Direct { four, six, .. } => {
                let (length, from) = from_either(four, six.as_ref(), buffer).await;
                Ok((from.into(), &buffer[..length]))
            }
            Self::Socks5 {
                socket, control, ..
            } => loop {
                let length = tokio::select! {
                    _ = control.read_u8() => return Err(NetProblem::HungUp),
                    received = socket.recv(buffer) => received,
                };
                match length {
                    Ok(length) => {
                        if let Some((from, start)) = unpack(&buffer[..length]) {
                            return Ok((from, &buffer[start..length]));
                        }
                    }
                    Err(_) => sleep(AFTER_ERROR).await,
                }
            },
            Self::Tunnel(tunnel) => {
                let (length, from) = tunnel.receive(buffer).await;
                Ok((from.into(), &buffer[..length]))
            }
            Self::Shadowsocks { sealed, .. } => loop {
                match sealed.receive(buffer).await {
                    Ok((length, from)) => return Ok((from, &buffer[..length])),
                    Err(_) => sleep(AFTER_ERROR).await,
                }
            },
            Self::Nowhere => pending().await,
        }
    }
}

/// The sender in the header of a `SOCKS5` datagram and where its data begins.
pub fn unpack(packet: &[u8]) -> Option<(Target, usize)> {
    // Two zeros and "not a fragment": pieces are not put together.
    let rest = packet.strip_prefix(&[0, 0, 0])?;
    let (target, data) = address::take(rest).ok()?;
    Some((target, packet.len() - data.len()))
}

async fn from_either(
    four: &UdpSocket,
    six: Option<&UdpSocket>,
    buffer: &mut [u8],
) -> (usize, SocketAddr) {
    loop {
        let ready = if let Some(six) = six {
            tokio::select! {
                _ = four.readable() => four,
                _ = six.readable() => six,
            }
        } else {
            let _ = four.readable().await;
            four
        };
        match ready.try_recv_from(buffer) {
            Ok(received) => return received,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(_) => sleep(AFTER_ERROR).await,
        }
    }
}

/// The socket for the datagrams, and the connection the proxy remembers it by.
async fn associated(
    dialer: &dyn Dialer,
    hop: &Ready,
    control: TcpStream,
) -> Result<(UdpSocket, Stream), NetProblem> {
    let server = control.peer_addr().map_err(|_| NetProblem::HungUp)?;
    let mut control: Stream = Box::new(control);
    in_time(socks5::greet(&mut control, hop.login())).await?;
    let relay = socks5::associate(&mut control).await?;
    // Many servers answer "at my own address" with zeros, some with an address of their home
    // network. Neither may send our datagrams to this computer or its neighbours: they go where
    // the server has answered.
    let found = dial::addresses(dialer, &relay.host, policy::allows_address).await;
    let first = found.ok().and_then(|found| found.first().copied());
    let relay = SocketAddr::new(first.unwrap_or(server.ip()), relay.port);
    Ok((connected(dialer, relay).await?, control))
}

async fn connected(dialer: &dyn Dialer, server: SocketAddr) -> Result<UdpSocket, NetProblem> {
    let connected = async {
        let socket = dialer.datagrams(server.ip()).await?;
        socket.connect(server).await?;
        Ok(socket)
    };
    connected
        .await
        .map_err(|_: io::Error| NetProblem::NoNetwork)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fragment_or_a_broken_header_is_dropped() {
        let packet = [0, 0, 0, 1, 1, 1, 1, 1, 0, 53, b'h', b'i'];
        let (target, start) = unpack(&packet).unwrap();
        assert_eq!(
            (target.to_string().as_str(), &packet[start..]),
            ("1.1.1.1:53", &b"hi"[..])
        );

        let mut fragment = packet;
        fragment[2] = 1;
        assert_eq!(unpack(&fragment), None);
        assert_eq!(unpack(&packet[..8]), None);
        assert_eq!(unpack(&[]), None);
    }
}
