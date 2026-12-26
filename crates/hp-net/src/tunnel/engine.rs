//! Carries packets between the stack and the servers of a tunnel.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use futures::StreamExt as _;
use futures::future::BoxFuture;
use futures::stream::FuturesUnordered;
use hp_domain::host::Host;
use hp_domain::route::tunnel::{Net, Tunnel, TunnelKeys};
use socket2::SockRef;
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, sleep_until};

use super::mask::Wardrobe;
use super::stack::Stack;
use crate::dial::{self, Miss};
use crate::{Dialer, Target};

/// The clock of `WireGuard`.
const TICK: Duration = Duration::from_millis(250);
/// Without a handshake for this long there is no connection to the server.
const DEAD_AFTER: Duration = Duration::from_secs(180);
/// A server whose name leads elsewhere now is looked up again this often.
const LOOK_AGAIN: Duration = Duration::from_secs(120);
const LARGEST: usize = 65535;
const ROOM: usize = 4 * 1024 * 1024;
/// Datagrams taken before the stack gets its turn.
const AT_ONCE: usize = 64;
/// Windows tells of a refused datagram as an error of the next read.
const AFTER_ERROR: Duration = Duration::from_millis(10);

/// One server.
struct Line {
    core: Tunn,
    /// As it was written down.
    server: Target,
    /// Where it is now.
    address: SocketAddr,
    looked_up: Instant,
    allowed: Vec<Net>,
    wardrobe: Option<Wardrobe>,
}

impl Line {
    fn has_shaken_hands(&self) -> bool {
        let last = self.core.time_since_last_handshake();
        last.is_some_and(|last| last < DEAD_AFTER)
    }
}

pub struct Engine {
    stack: Arc<Stack>,
    dialer: Arc<dyn Dialer>,
    lines: Vec<Line>,
    /// One for each kind of address the servers have.
    four: Option<UdpSocket>,
    six: Option<UdpSocket>,
    /// Whether some server has answered lately.
    is_alive: watch::Sender<bool>,
    /// Servers that are being looked up again. The others go on meanwhile.
    searches: FuturesUnordered<BoxFuture<'static, (usize, Result<SocketAddr, Miss>)>>,
    buffer: Vec<u8>,
}

impl Engine {
    pub async fn new(
        tunnel: &Tunnel,
        keys: &TunnelKeys,
        stack: Arc<Stack>,
        dialer: Arc<dyn Dialer>,
        is_alive: watch::Sender<bool>,
    ) -> Result<Self, Miss> {
        let private = StaticSecret::from(*keys.private.expose());
        let own = PublicKey::from(&private).to_bytes();
        let mut lines = Vec::new();
        for (ix, peer) in (0..).zip(&tunnel.peers) {
            let server = Target {
                host: peer.host.clone(),
                port: peer.port.get(),
            };
            let address = dial::server(&*dialer, &server).await?;
            let shared = keys.shared.get(lines.len()).and_then(Option::as_ref);
            let public = peer.public_key.0;
            let mask = tunnel.mask.clone();
            lines.push(Line {
                core: Tunn::new(
                    private.clone(),
                    PublicKey::from(public),
                    shared.map(|key| *key.expose()),
                    (peer.keepalive > 0).then_some(peer.keepalive),
                    ix,
                    None,
                ),
                server,
                address,
                looked_up: Instant::now(),
                allowed: peer.allowed.clone(),
                wardrobe: mask.map(|mask| Wardrobe::new(mask, &public, &own)),
            });
        }
        let mut engine = Self {
            stack,
            four: None,
            six: None,
            lines,
            is_alive,
            searches: FuturesUnordered::new(),
            buffer: vec![0; LARGEST],
            dialer,
        };
        engine.open_sockets().await?;
        Ok(engine)
    }

    async fn open_sockets(&mut self) -> Result<(), Miss> {
        for line in &self.lines {
            let socket = if line.address.is_ipv4() {
                &mut self.four
            } else {
                &mut self.six
            };
            if socket.is_none() {
                let opened = self.dialer.datagrams(line.address.ip()).await?;
                make_room(&opened);
                *socket = Some(opened);
            }
        }
        Ok(())
    }

    /// Works until the tunnel is dropped.
    pub async fn run(mut self) {
        for ix in 0..self.lines.len() {
            self.greet(ix).await;
        }
        let mut tick = Instant::now() + TICK;
        let mut again = tick;
        let stack = Arc::clone(&self.stack);
        let mut four = vec![0; LARGEST];
        let mut six = vec![0; LARGEST];
        loop {
            tokio::select! {
                received = receive(self.four.as_ref(), &mut four) => {
                    self.take(received, &mut four, true).await;
                }
                received = receive(self.six.as_ref(), &mut six) => {
                    self.take(received, &mut six, false).await;
                }
                Some((ix, found)) = self.searches.next() => self.meet_again(ix, found).await,
                () = stack.stirred() => {}
                () = sleep_until(again) => {}
            }
            if tick <= Instant::now() {
                self.keep_time().await;
                tick = Instant::now() + TICK;
            }
            let (packets, pause) = stack.work();
            for packet in packets {
                self.send_out(&packet).await;
            }
            again = pause.map_or(tick, |pause| tick.min(Instant::now() + pause));
        }
    }

    /// A datagram and whatever else has come meanwhile.
    async fn take(
        &mut self,
        first: io::Result<(usize, SocketAddr)>,
        buffer: &mut [u8],
        four: bool,
    ) {
        let mut received = first;
        for _ in 0..AT_ONCE {
            match received {
                Ok((length, from)) => self.open(&mut buffer[..length], from).await,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return,
                Err(_) => {
                    sleep(AFTER_ERROR).await;
                    return;
                }
            }
            let socket = if four { &self.four } else { &self.six };
            let Some(socket) = socket else { return };
            received = socket.try_recv_from(buffer);
        }
    }

    async fn open(&mut self, datagram: &mut [u8], from: SocketAddr) {
        // Each server wears its own clothes, so the address tells first whose they are.
        let of_address = self.lines.iter().position(|line| line.address == from);
        let Some(ix) = of_address.or_else(|| self.of_number(datagram)) else {
            return;
        };
        let line = &mut self.lines[ix];
        let (start, end) = match &mut line.wardrobe {
            Some(wardrobe) => match wardrobe.undress(datagram) {
                Some(place) => place,
                None => return,
            },
            None => (0, datagram.len()),
        };
        let mut packet = &datagram[start..end];
        loop {
            let line = &mut self.lines[ix];
            match line
                .core
                .decapsulate(Some(from.ip()), packet, &mut self.buffer)
            {
                TunnResult::WriteToNetwork(answer) => {
                    let length = answer.len();
                    self.send(ix, length).await;
                    // Whatever has waited for the handshake goes now.
                    packet = &[];
                }
                TunnResult::WriteToTunnelV4(inner, source) => {
                    let source = IpAddr::V4(source);
                    if line.allowed.iter().any(|net| net.contains(source)) {
                        self.stack.take_in(inner);
                    }
                    break;
                }
                TunnResult::WriteToTunnelV6(inner, source) => {
                    let source = IpAddr::V6(source);
                    if line.allowed.iter().any(|net| net.contains(source)) {
                        self.stack.take_in(inner);
                    }
                    break;
                }
                TunnResult::Done => break,
                TunnResult::Err(error) => {
                    tracing::debug!(?error, "a packet of the tunnel was not taken");
                    break;
                }
            }
        }
        if !*self.is_alive.borrow() && self.has_shaken_hands() {
            self.is_alive.send_replace(true);
        }
    }

    /// A server may answer from another address than it was asked at. The number it sends back
    /// was ours: its higher part is the place of the server.
    fn of_number(&self, datagram: &[u8]) -> Option<usize> {
        let at = match datagram.first()? {
            2 => 8,
            3 | 4 => 4,
            _ => return None,
        };
        let number = datagram.get(at..at + 4)?.try_into().ok()?;
        let ix = usize::try_from(u32::from_le_bytes(number) >> 8).ok()?;
        (ix < self.lines.len()).then_some(ix)
    }

    fn has_shaken_hands(&self) -> bool {
        self.lines.iter().any(Line::has_shaken_hands)
    }

    async fn greet(&mut self, ix: usize) {
        let greeting = self.lines[ix]
            .core
            .format_handshake_initiation(&mut self.buffer, false);
        if let TunnResult::WriteToNetwork(greeting) = greeting {
            let length = greeting.len();
            self.send(ix, length).await;
        }
    }

    async fn keep_time(&mut self) {
        for ix in 0..self.lines.len() {
            if let TunnResult::WriteToNetwork(packet) =
                self.lines[ix].core.update_timers(&mut self.buffer)
            {
                let length = packet.len();
                self.send(ix, length).await;
            }
        }
        let is_alive = self.has_shaken_hands();
        self.is_alive
            .send_if_modified(|known| std::mem::replace(known, is_alive) != is_alive);
        self.look_again();
    }

    /// A server that is silent may have moved.
    fn look_again(&mut self) {
        for (ix, line) in self.lines.iter_mut().enumerate() {
            let is_known = line.has_shaken_hands() || matches!(line.server.host, Host::Ip(_));
            if is_known || line.looked_up.elapsed() < LOOK_AGAIN {
                continue;
            }
            line.looked_up = Instant::now();
            let (dialer, server) = (Arc::clone(&self.dialer), line.server.clone());
            let search = async move { (ix, dial::server(&*dialer, &server).await) };
            self.searches.push(Box::pin(search));
        }
    }

    async fn meet_again(&mut self, ix: usize, found: Result<SocketAddr, Miss>) {
        if let Ok(address) = found {
            self.lines[ix].address = address;
        }
        let _ = self.open_sockets().await;
        self.greet(ix).await;
    }

    /// Seals a packet of the stack and sends it to the server that leads there. A packet for
    /// nobody is lost: there is no other way out.
    async fn send_out(&mut self, packet: &[u8]) {
        let Some(to) = Tunn::dst_address(packet) else {
            return;
        };
        let leads = |line: &Line| {
            let nets = line.allowed.iter().filter(|net| net.contains(to));
            nets.map(|net| net.bits).max()
        };
        let ways = self.lines.iter().enumerate();
        let best = ways
            .filter_map(|(ix, line)| Some((leads(line)?, ix)))
            .max_by_key(|(bits, _)| *bits);
        let Some((_, ix)) = best else { return };
        if let TunnResult::WriteToNetwork(sealed) =
            self.lines[ix].core.encapsulate(packet, &mut self.buffer)
        {
            let length = sealed.len();
            self.send(ix, length).await;
        }
    }

    /// Sends the first `length` bytes of the buffer to a server.
    async fn send(&mut self, ix: usize, length: usize) {
        let line = &mut self.lines[ix];
        let socket = if line.address.is_ipv4() {
            &self.four
        } else {
            &self.six
        };
        let Some(socket) = socket else { return };
        let packet = &self.buffer[..length];
        // What cannot be sent is lost, as on any network, and the tunnel sends it again.
        let sent = match &mut line.wardrobe {
            None => socket.send_to(packet, line.address).await.map(|_| ()),
            Some(wardrobe) => {
                let mut sent = Ok(());
                for datagram in wardrobe.dress(packet) {
                    sent = socket.send_to(&datagram, line.address).await.map(|_| ());
                }
                sent
            }
        };
        if let Err(error) = sent {
            tracing::debug!(kind = ?error.kind(), "a packet did not reach the server");
        }
    }
}

/// A whole window of a fast site arrives at once, and what does not fit is lost. Windows gives
/// 64 KB by itself.
pub fn make_room(socket: &UdpSocket) {
    let socket = SockRef::from(socket);
    // A smaller room is slower, not wrong.
    let _ = socket.set_recv_buffer_size(ROOM);
    let _ = socket.set_send_buffer_size(ROOM);
}

async fn receive(socket: Option<&UdpSocket>, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
    match socket {
        Some(socket) => socket.recv_from(buffer).await,
        None => std::future::pending().await,
    }
}
