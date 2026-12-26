//! TCP and UDP inside a tunnel. Windows knows nothing of it: packets go into queues in memory,
//! and the engine carries them between the queues and the servers.

use std::collections::{HashSet, VecDeque};
use std::future::poll_fn;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use hp_domain::route::tunnel::Net;
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::{tcp, udp};
use smoltcp::time::Instant;
use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr, IpEndpoint, IpListenEndpoint};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::Notify;

/// What a site may send before we have taken anything: the speed of a far site hangs on it.
const RECEIVE: usize = 256 * 1024;
const SEND: usize = 128 * 1024;
const DATAGRAMS: usize = 128;
const DATAGRAM_BYTES: usize = 128 * 1024;
/// More packets than this wait for nobody.
const QUEUE: usize = 1024;
/// A site that says nothing is asked this often whether it is still there.
const STILL_THERE: smoltcp::time::Duration = smoltcp::time::Duration::from_secs(45);
/// A connection whose site has not answered for this long, whatever it was asked, is over. A
/// few of the questions may get lost.
const GONE: smoltcp::time::Duration = smoltcp::time::Duration::from_secs(180);
/// How long a closed connection has for its last words.
const LAST_WORDS: Duration = Duration::from_secs(10);
/// Ports a system gives to programs.
const PORTS: std::ops::RangeInclusive<u16> = 49152..=65535;

/// Whole IP packets on their way in and out.
struct Queue {
    from_tunnel: VecDeque<Vec<u8>>,
    to_tunnel: VecDeque<Vec<u8>>,
    mtu: usize,
}

struct Arrived(Vec<u8>);
struct Leaving<'a>(&'a mut VecDeque<Vec<u8>>);

impl RxToken for Arrived {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, read: F) -> R {
        read(&self.0)
    }
}

impl TxToken for Leaving<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, length: usize, write: F) -> R {
        let mut packet = vec![0; length];
        let result = write(&mut packet);
        self.0.push_back(packet);
        result
    }
}

impl Device for Queue {
    type RxToken<'a> = Arrived;
    type TxToken<'a> = Leaving<'a>;

    fn receive(&mut self, _: Instant) -> Option<(Arrived, Leaving<'_>)> {
        if self.to_tunnel.len() >= QUEUE {
            return None;
        }
        let packet = self.from_tunnel.pop_front()?;
        Some((Arrived(packet), Leaving(&mut self.to_tunnel)))
    }

    fn transmit(&mut self, _: Instant) -> Option<Leaving<'_>> {
        (self.to_tunnel.len() < QUEUE).then_some(Leaving(&mut self.to_tunnel))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut capabilities = DeviceCapabilities::default();
        capabilities.medium = Medium::Ip;
        capabilities.max_transmission_unit = self.mtu;
        capabilities
    }
}

struct Inner {
    interface: Interface,
    sockets: SocketSet<'static>,
    queue: Queue,
    ports: HashSet<u16>,
    /// Connections nobody holds any more, until they have said their last words.
    leaving: Vec<(SocketHandle, u16, tokio::time::Instant)>,
}

/// Shared by the connections and the engine, each of which holds it only for a moment.
pub struct Stack {
    inner: Mutex<Inner>,
    /// Something has been written, read or closed: there may be packets to send.
    stirred: Notify,
    began: tokio::time::Instant,
}

impl Stack {
    pub fn new(addresses: &[Net], mtu: u16) -> Arc<Self> {
        let mut queue = Queue {
            from_tunnel: VecDeque::new(),
            to_tunnel: VecDeque::new(),
            mtu: mtu.into(),
        };
        let mut config = Config::new(HardwareAddress::Ip);
        config.random_seed = u64::from_le_bytes(super::random());
        let mut interface = Interface::new(config, &mut queue, Instant::ZERO);
        interface.update_ip_addrs(|own| {
            for net in addresses {
                // `Tunnel::check` allows no more than there is room for.
                let _ = own.push(IpCidr::new(net.ip.into(), net.bits));
            }
        });
        // Every packet goes into the tunnel; which server gets it, the engine decides.
        if let Some(own) = interface.ipv4_addr() {
            let _ = interface.routes_mut().add_default_ipv4_route(own);
        }
        if let Some(own) = interface.ipv6_addr() {
            let _ = interface.routes_mut().add_default_ipv6_route(own);
        }
        let inner = Inner {
            interface,
            sockets: SocketSet::new(Vec::new()),
            queue,
            ports: HashSet::new(),
            leaving: Vec::new(),
        };
        Arc::new(Self {
            inner: Mutex::new(inner),
            stirred: Notify::new(),
            began: tokio::time::Instant::now(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub async fn stirred(&self) {
        self.stirred.notified().await;
    }

    /// A packet has come out of the tunnel.
    pub fn take_in(&self, packet: &[u8]) {
        let mut inner = self.lock();
        if inner.queue.from_tunnel.len() < QUEUE {
            inner.queue.from_tunnel.push_back(packet.to_vec());
        }
    }

    /// Lets the connections work. Returns the packets for the servers and when to come again.
    pub fn work(&self) -> (VecDeque<Vec<u8>>, Option<Duration>) {
        let now = i64::try_from(self.began.elapsed().as_millis()).unwrap_or(i64::MAX);
        let now = Instant::from_millis(now);
        let mut inner = self.lock();
        let Inner {
            interface,
            sockets,
            queue,
            ports,
            leaving,
        } = &mut *inner;
        interface.poll(now, queue, sockets);
        leaving.retain(|(handle, port, since)| {
            let socket = sockets.get_mut::<tcp::Socket<'_>>(*handle);
            if since.elapsed() > LAST_WORDS {
                socket.abort();
            }
            let is_over = match socket.state() {
                // Its site still has to hear of it.
                tcp::State::Closed => socket.remote_endpoint().is_none(),
                state => state == tcp::State::TimeWait,
            };
            if is_over {
                sockets.remove(*handle);
                ports.remove(port);
            }
            !is_over
        });
        let again = interface.poll_delay(now, sockets);
        (
            std::mem::take(&mut queue.to_tunnel),
            again.map(|pause| Duration::from_micros(pause.total_micros())),
        )
    }

    pub async fn connect(self: &Arc<Self>, to: SocketAddr) -> io::Result<Connection> {
        let connection = {
            let mut inner = self.lock();
            let buffer = |size| tcp::SocketBuffer::new(vec![0; size]);
            let mut socket = tcp::Socket::new(buffer(RECEIVE), buffer(SEND));
            socket.set_nagle_enabled(false);
            socket.set_ack_delay(None);
            socket.set_congestion_control(tcp::CongestionControl::Cubic);
            socket.set_keep_alive(Some(STILL_THERE));
            socket.set_timeout(Some(GONE));
            let port = inner.free_port();
            let opened = socket.connect(inner.interface.context(), endpoint(to), port);
            opened.map_err(|_| io::ErrorKind::NetworkUnreachable)?;
            inner.ports.insert(port);
            let handle = inner.sockets.add(socket);
            Connection {
                stack: Arc::clone(self),
                handle,
                port,
            }
        };
        self.stirred.notify_one();
        connection.opened().await?;
        Ok(connection)
    }

    /// A place to send datagrams from.
    pub fn datagrams(self: &Arc<Self>) -> io::Result<Letters> {
        let mut inner = self.lock();
        let port = inner.free_port();
        self.letters(&mut inner, IpListenEndpoint::from(port), Some(port))
    }

    fn letters(
        self: &Arc<Self>,
        inner: &mut Inner,
        at: IpListenEndpoint,
        port: Option<u16>,
    ) -> io::Result<Letters> {
        let buffer = || {
            let empty = vec![udp::PacketMetadata::EMPTY; DATAGRAMS];
            udp::PacketBuffer::new(empty, vec![0; DATAGRAM_BYTES])
        };
        let mut socket = udp::Socket::new(buffer(), buffer());
        socket.bind(at).map_err(|_| io::ErrorKind::AddrInUse)?;
        inner.ports.extend(port);
        Ok(Letters {
            stack: Arc::clone(self),
            handle: inner.sockets.add(socket),
            port,
        })
    }
}

impl Inner {
    fn free_port(&self) -> u16 {
        let count = PORTS.end() - PORTS.start() + 1;
        let start = u16::from_le_bytes(super::random()) % count;
        let mut ports = (0..count).map(|step| PORTS.start() + (start + step) % count);
        // The limits of an entrance are far below the number of ports.
        ports
            .find(|port| !self.ports.contains(port))
            .unwrap_or(*PORTS.start())
    }
}

fn endpoint(address: SocketAddr) -> IpEndpoint {
    IpEndpoint::new(address.ip().into(), address.port())
}

fn address(endpoint: IpEndpoint) -> SocketAddr {
    let ip = match endpoint.addr {
        IpAddress::Ipv4(ip) => IpAddr::V4(ip),
        IpAddress::Ipv6(ip) => IpAddr::V6(ip),
    };
    SocketAddr::new(ip, endpoint.port)
}

/// A TCP connection inside the tunnel.
pub struct Connection {
    stack: Arc<Stack>,
    handle: SocketHandle,
    /// Ours, given back at the end; 0 for a connection somebody has opened to us.
    port: u16,
}

impl Connection {
    fn with<R>(&self, act: impl FnOnce(&mut tcp::Socket<'static>) -> R) -> R {
        act(self.stack.lock().sockets.get_mut(self.handle))
    }

    /// Waits for the answer to the first packet.
    async fn opened(&self) -> io::Result<()> {
        poll_fn(|context| {
            self.with(|socket| match socket.state() {
                tcp::State::SynSent | tcp::State::SynReceived | tcp::State::Listen => {
                    socket.register_send_waker(context.waker());
                    socket.register_recv_waker(context.waker());
                    Poll::Pending
                }
                tcp::State::Closed => Poll::Ready(Err(io::ErrorKind::ConnectionRefused.into())),
                _ => Poll::Ready(Ok(())),
            })
        })
        .await
    }
}

impl AsyncRead for Connection {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let read = self.with(
            |socket| match socket.recv_slice(buffer.initialize_unfilled()) {
                Ok(0) => {
                    socket.register_recv_waker(context.waker());
                    Poll::Pending
                }
                Ok(read) => Poll::Ready(Ok(read)),
                Err(tcp::RecvError::Finished) => Poll::Ready(Ok(0)),
                Err(tcp::RecvError::InvalidState) => {
                    Poll::Ready(Err(io::Error::from(io::ErrorKind::ConnectionReset)))
                }
            },
        );
        read.map_ok(|read| {
            buffer.advance(read);
            // There is room for more, and the site has to learn about it.
            self.stack.stirred.notify_one();
        })
    }
}

impl AsyncWrite for Connection {
    fn poll_write(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let written = self.with(|socket| match socket.send_slice(bytes) {
            Ok(0) if !bytes.is_empty() => {
                socket.register_send_waker(context.waker());
                Poll::Pending
            }
            Ok(written) => Poll::Ready(Ok(written)),
            Err(tcp::SendError::InvalidState) => {
                Poll::Ready(Err(io::Error::from(io::ErrorKind::BrokenPipe)))
            }
        });
        if written.is_ready() {
            self.stack.stirred.notify_one();
        }
        written
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.with(tcp::Socket::close);
        self.stack.stirred.notify_one();
        Poll::Ready(Ok(()))
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let mut inner = self.stack.lock();
        inner
            .sockets
            .get_mut::<tcp::Socket<'_>>(self.handle)
            .close();
        let leaving = (self.handle, self.port, tokio::time::Instant::now());
        inner.leaving.push(leaving);
        drop(inner);
        self.stack.stirred.notify_one();
    }
}

/// A UDP socket inside the tunnel.
pub struct Letters {
    stack: Arc<Stack>,
    handle: SocketHandle,
    port: Option<u16>,
}

impl Letters {
    /// A datagram that does not fit into the queue is lost, as datagrams are.
    pub fn send(&self, to: SocketAddr, data: &[u8]) {
        let mut inner = self.stack.lock();
        let socket = inner.sockets.get_mut::<udp::Socket<'_>>(self.handle);
        if socket.send_slice(data, endpoint(to)).is_err() {
            tracing::trace!("a datagram did not fit into the tunnel");
        }
        drop(inner);
        self.stack.stirred.notify_one();
    }

    pub async fn receive(&self, buffer: &mut [u8]) -> (usize, SocketAddr) {
        poll_fn(|context| {
            let mut inner = self.stack.lock();
            let socket = inner.sockets.get_mut::<udp::Socket<'_>>(self.handle);
            loop {
                match socket.recv_slice(buffer) {
                    Ok((length, from)) => return Poll::Ready((length, address(from.endpoint))),
                    // Longer than the buffer: it is gone, and the next one may fit.
                    Err(udp::RecvError::Truncated) => {}
                    Err(udp::RecvError::Exhausted) => {
                        socket.register_recv_waker(context.waker());
                        return Poll::Pending;
                    }
                }
            }
        })
        .await
    }
}

impl Drop for Letters {
    fn drop(&mut self) {
        let mut inner = self.stack.lock();
        inner.sockets.remove(self.handle);
        if let Some(port) = &self.port {
            inner.ports.remove(port);
        }
    }
}

/// The other end of a tunnel, for the tests.
#[cfg(feature = "test-support")]
impl Stack {
    /// Takes packets to every address, as a server that leads to the internet does.
    pub fn takes_everything(&self) {
        self.lock().interface.set_any_ip(true);
    }

    /// Waits for one connection to `at`.
    pub fn listen(self: &Arc<Self>, at: SocketAddr) -> Connection {
        let buffer = |size| tcp::SocketBuffer::new(vec![0; size]);
        let mut socket = tcp::Socket::new(buffer(RECEIVE), buffer(SEND));
        let _ = socket.listen(endpoint(at));
        Connection {
            handle: self.lock().sockets.add(socket),
            stack: Arc::clone(self),
            port: 0,
        }
    }

    /// Takes the datagrams sent to `at`.
    pub fn letters_to(self: &Arc<Self>, at: SocketAddr) -> io::Result<Letters> {
        self.letters(&mut self.lock(), endpoint(at).into(), None)
    }
}

#[cfg(feature = "test-support")]
impl Connection {
    pub async fn accepted(&self) -> io::Result<()> {
        self.opened().await
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::sync::watch;
    use tokio::time::sleep;

    use super::*;

    const HERE: &str = "10.0.0.2";
    const SITE: &str = "10.0.0.1";

    /// Two stacks with a cable between them. The clock jumps ahead whenever there is nothing
    /// to do.
    struct Cable {
        here: Arc<Stack>,
        site: Arc<Stack>,
        is_cut: watch::Sender<bool>,
    }

    impl Cable {
        fn new() -> Self {
            let [here, site] = [HERE, SITE].map(|own| Stack::new(&[own.parse().unwrap()], 1420));
            let (is_cut, cut) = watch::channel(false);
            let (one, other) = (Arc::clone(&here), Arc::clone(&site));
            tokio::spawn(async move {
                loop {
                    for (from, to) in [(&one, &other), (&other, &one)] {
                        for packet in from.work().0 {
                            if !*cut.borrow() {
                                to.take_in(&packet);
                            }
                        }
                    }
                    sleep(Duration::from_millis(5)).await;
                }
            });
            Self { here, site, is_cut }
        }

        /// Our end of a connection and the end of the site.
        async fn connect(&self) -> (Connection, Connection) {
            let at = SocketAddr::new(SITE.parse().unwrap(), 80);
            let site = self.site.listen(at);
            let ours = self.here.connect(at).await.unwrap();
            site.accepted().await.unwrap();
            (ours, site)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_lives_through_silence_and_not_without_its_site() {
        let cable = Cable::new();
        let (mut ours, mut site) = cable.connect().await;
        sleep(Duration::from_secs(3600)).await;
        site.write_all(b"news").await.unwrap();
        let mut news = [0; 4];
        ours.read_exact(&mut news).await.unwrap();
        assert_eq!(&news, b"news");

        cable.is_cut.send_replace(true);
        let since = tokio::time::Instant::now();
        assert!(ours.read(&mut news).await.is_err());
        assert!(since.elapsed() < Duration::from_secs(200));
    }

    /// Whoever leaves in the middle of a talk does not leave the site waiting.
    #[tokio::test(start_paused = true)]
    async fn a_site_hears_that_a_connection_is_broken_off() {
        let cable = Cable::new();
        let (ours, mut site) = cable.connect().await;
        drop(ours);
        assert_eq!(site.read(&mut [0]).await.unwrap(), 0);
        // It goes on talking, and nobody listens.
        sleep(LAST_WORDS + Duration::from_secs(1)).await;
        assert_eq!(site.with(|socket| socket.state()), tcp::State::Closed);
        assert_eq!(cable.here.lock().sockets.iter().count(), 0);
    }
}
