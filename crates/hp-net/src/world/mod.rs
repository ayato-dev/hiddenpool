//! A small world on this computer: sites, proxies of every kind and a dialer that writes down
//! every use of it. The proxies here are written apart from the code they test.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    missing_debug_implementations,
    reason = "a broken helper must fail its test"
)]

mod program;
mod vpn;

use std::collections::{HashMap, HashSet};
use std::future::pending;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::check::{Page, Probes, Services};
use crate::{Dialer, Entrance, Limits, Opening, Route, Slips, Straight, System, Target};
use futures::future::BoxFuture;
use hp_domain::Secret;
use hp_domain::host::Host;
use hp_domain::route::{Cipher, Hop, Protocol, Proxy};
use shadowsocks::config::{ServerConfig, ServerType};
use shadowsocks::context::Context;
use shadowsocks::crypto::CipherKind;
use shadowsocks::relay::socks5::Address;
use shadowsocks::relay::tcprelay::ProxyServerStream;
use shadowsocks::relay::udprelay::ProxySocket;
use shadowsocks::relay::udprelay::proxy_socket::UdpSocketType;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{Notify, Semaphore};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig as TlsConfig;
use tokio_rustls::rustls::pki_types::PrivateKeyDer;

pub use program::{BRIEF, REFUSED, pretend_tor, pretend_xray};
pub use vpn::{Vpn, vpn};

pub const SITE: &str = "site.test";
/// A public address that the dialer of a test leads to the site.
pub const PUBLIC: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));

/// Where public services tell names over HTTPS. Nobody is there unless a test puts somebody.
pub const NAME_SERVICES: [&str; 3] = ["1.1.1.1", "8.8.8.8", "9.9.9.9"];

/// What names mean outside this computer, and what the proxies were asked for.
#[derive(Debug, Clone, Default)]
pub struct Outside {
    names: Arc<Mutex<HashMap<String, SocketAddr>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Outside {
    /// A world with one site that sends back whatever it gets.
    pub async fn with_a_site() -> Self {
        let outside = Self::default();
        outside.names(SITE, echo().await);
        outside
    }

    pub fn names(&self, name: &str, address: SocketAddr) {
        self.names.lock().unwrap().insert(name.into(), address);
    }

    /// Every name there is.
    pub fn all(&self) -> Vec<String> {
        self.names.lock().unwrap().keys().cloned().collect()
    }

    /// Where the name leads.
    pub fn address_of(&self, name: &str) -> SocketAddr {
        self.names.lock().unwrap()[name]
    }

    pub fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }

    /// A page that always answers `answer`, headers and all.
    pub async fn says(&self, name: &str, answer: &'static str) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        self.names(name, listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut request = [0; 1024];
                    let _ = stream.read(&mut request).await;
                    let _ = stream.write_all(answer.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
    }

    /// A STUN server that tells everybody the same address.
    pub async fn stun(&self, name: &str, ip: Ipv4Addr) {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        self.names(name, socket.local_addr().unwrap());
        tokio::spawn(async move {
            let mut packet = [0; 64];
            while let Ok((20, from)) = socket.recv_from(&mut packet).await {
                let mut answer = vec![1, 1, 0, 12];
                answer.extend(&packet[4..20]);
                // A plain address, as old servers send it.
                answer.extend([0, 1, 0, 8, 0, 1, 0, 80]);
                answer.extend(ip.octets());
                socket.send_to(&answer, from).await.unwrap();
            }
        });
    }

    /// The services of a check, by the names this world gives them. Those that see this computer
    /// have names of their own.
    pub fn services() -> Services {
        let mut own = Self::probes();
        let pages = own.v4.iter_mut().chain(&mut own.v6).chain(&mut own.places);
        let pages = pages.chain([&mut own.v4_spare, &mut own.ping]);
        let targets = pages.map(|page| &mut page.target).chain(&mut own.stun);
        for target in targets {
            target.host = format!("own-{}", target.host).parse().unwrap();
        }
        Services {
            own,
            hidden: Self::probes(),
        }
    }

    /// Those that are asked about ways through proxies.
    pub fn probes() -> Probes {
        let target = |name: &str| Target {
            host: name.parse().unwrap(),
            port: 80,
        };
        let page = |name: &str| Page {
            secure: false,
            target: target(name),
            path: "/".to_owned(),
        };
        Probes {
            v4: ["a.test", "b.test", "c.test"].map(page).into(),
            v4_spare: page("spare.test"),
            v6: vec![page("six.test")],
            ping: page("ping.test"),
            stun: vec![target("silent.test"), target("stun.test")],
            places: ["map.test", "atlas.test"].map(page).into(),
        }
    }

    /// The same for an entrance without a tripwire, which would ask for pages of its own.
    pub fn unwatched() -> Probes {
        Probes {
            v4: Vec::new(),
            ..Self::probes()
        }
    }

    /// Everybody who leaves this world is seen under `ip`.
    pub async fn exits_at(&self, ip: Ipv4Addr) {
        let answer = page_with(&ip.to_string());
        for own in ["", "own-"] {
            for name in ["a.test", "b.test", "c.test"] {
                self.says(&format!("{own}{name}"), answer).await;
            }
            let ping = "HTTP/1.1 204 No Content\r\n\r\n";
            self.says(&format!("{own}ping.test"), ping).await;
            self.stun(&format!("{own}stun.test"), ip).await;
        }
    }

    /// Writes down where its pages are, for a process that has [`read_names_in`] this `file`.
    pub fn tells(&self, file: &Path) {
        let names = self.names.lock().unwrap();
        let pages = names
            .iter()
            .filter(|(name, _)| !name.ends_with("stun.test"));
        let lines: Vec<String> = pages
            .map(|(name, address)| format!("{name} {address}"))
            .collect();
        std::fs::write(file, lines.join("\n")).unwrap();
    }

    pub fn find(&self, name: &str) -> Option<SocketAddr> {
        if !NAME_SERVICES.contains(&name) {
            let is_name = name.parse::<IpAddr>().is_err();
            assert!(is_name, "only names are asked for, not {name}");
            self.asked.lock().unwrap().push(name.into());
        }
        self.names.lock().unwrap().get(name).copied()
    }
}

/// A service that tells the address it sees and does not hang up by itself.
#[derive(Debug, Clone)]
pub struct Teller {
    ip: Arc<Mutex<Ipv4Addr>>,
    /// How many connections it holds, and what ends them all.
    open: Arc<AtomicUsize>,
    tears: Arc<Notify>,
}

impl Teller {
    pub async fn at(outside: &Outside, name: &str, ip: Ipv4Addr) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        outside.names(name, listener.local_addr().unwrap());
        let teller = Self {
            ip: Arc::new(Mutex::new(ip)),
            open: Arc::default(),
            tears: Arc::default(),
        };
        let this = teller.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let this = this.clone();
                tokio::spawn(async move {
                    this.open.fetch_add(1, Ordering::Relaxed);
                    tokio::select! {
                        () = this.tears.notified() => {}
                        () = this.talk(stream) => {}
                    }
                    this.open.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });
        teller
    }

    async fn talk(&self, mut stream: TcpStream) {
        let mut request = [0; 1024];
        while let Ok(1..) = stream.read(&mut request).await {
            let answer = page_with(&self.ip.lock().unwrap().to_string());
            if stream.write_all(answer.as_bytes()).await.is_err() {
                return;
            }
        }
    }

    /// Waits until somebody keeps a connection to it.
    pub async fn is_held(&self) {
        while self.open.load(Ordering::Relaxed) == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    /// From now on everybody is seen under `ip`. What is open stays.
    pub fn shows(&self, ip: Ipv4Addr) {
        *self.ip.lock().unwrap() = ip;
    }

    /// The program on the way is switched off, or on again: whatever goes through it ends, and
    /// from now on everybody is seen under `ip`.
    pub fn switches(&self, ip: Ipv4Addr) {
        self.shows(ip);
        self.tears.notify_waiters();
    }
}

/// The whole answer of a page with this text and a line break.
pub fn page_with(text: &str) -> &'static str {
    let length = text.len() + 1;
    format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{text}\n").leak()
}

/// A site for connections and datagrams on one port: it answers with what it hears.
pub async fn echo() -> SocketAddr {
    let (listener, datagrams) = one_port_for_both().await;
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut from, mut to) = stream.split();
                let _ = tokio::io::copy(&mut from, &mut to).await;
                let _ = to.shutdown().await;
            });
        }
    });
    tokio::spawn(async move {
        let mut buffer = vec![0; 65_536];
        loop {
            if let Ok((length, from)) = datagrams.recv_from(&mut buffer).await {
                let _ = datagrams.send_to(&buffer[..length], from).await;
            }
        }
    });
    address
}

/// A port free for connections may be taken for datagrams, so a few are tried.
async fn one_port_for_both() -> (TcpListener, UdpSocket) {
    loop {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        if let Ok(datagrams) = UdpSocket::bind(listener.local_addr().unwrap()).await {
            return (listener, datagrams);
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    Http,
    Https,
    Socks4,
    Socks5,
    /// `SOCKS5` that says nothing at all to whoever wants to send datagrams.
    Mute,
    Shadowsocks(Cipher),
}

pub const KEY: &str = "AAECAwQFBgcICQoLDA0ODw==";

/// A proxy on this computer. It lets in only with `login` and `password`, if there are any.
pub async fn proxy(
    outside: &Outside,
    kind: Kind,
    login: &'static str,
    password: &'static str,
) -> SocketAddr {
    let (listener, datagrams) = one_port_for_both().await;
    let address = listener.local_addr().unwrap();
    let outside = outside.clone();
    if let Kind::Shadowsocks(cipher) = kind {
        shadowsocks_server(listener, datagrams, cipher, password, outside);
        return address;
    }
    let acceptor = matches!(kind, Kind::Https).then(own_certificate);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (outside, acceptor) = (outside.clone(), acceptor.clone());
            tokio::spawn(async move {
                match (kind, acceptor) {
                    (_, Some(acceptor)) => {
                        if let Ok(stream) = acceptor.accept(stream).await {
                            http(stream, login, password, &outside).await;
                        }
                    }
                    (Kind::Socks4, _) => socks4(stream, login, &outside).await,
                    (Kind::Socks5 | Kind::Mute, _) => {
                        let is_mute = matches!(kind, Kind::Mute);
                        socks5(stream, login, password, is_mute, &outside).await;
                    }
                    _ => http(stream, login, password, &outside).await,
                }
            });
        }
    });
    address
}

fn own_certificate() -> TlsAcceptor {
    let made = rcgen::generate_simple_self_signed(["proxy.test".to_owned()]).unwrap();
    let key = PrivateKeyDer::try_from(made.signing_key.serialize_der()).unwrap();
    let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
    let config = TlsConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![made.cert.der().clone()], key)
        .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

async fn http(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    login: &str,
    password: &str,
    outside: &Outside,
) {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let Ok(byte) = stream.read_u8().await else {
            return;
        };
        head.push(byte);
    }
    let head = String::from_utf8(head).unwrap();
    let pair = head
        .lines()
        .find_map(|line| line.strip_prefix("Proxy-Authorization: Basic "));
    let sent = pair.map(|pair| {
        use base64::Engine as _;
        let pair = base64::engine::general_purpose::STANDARD
            .decode(pair)
            .unwrap();
        String::from_utf8(pair).unwrap()
    });
    if !login.is_empty() && sent != Some(format!("{login}:{password}")) {
        let _ = stream
            .write_all(b"HTTP/1.1 407 Who are you\r\nContent-Length: 0\r\n\r\n")
            .await;
        return;
    }
    let target = head
        .strip_prefix("CONNECT ")
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    let (name, _) = target.rsplit_once(':').unwrap();
    match outside.find(name) {
        Some(address) => {
            let mut site = TcpStream::connect(address).await.unwrap();
            let answer = b"HTTP/1.1 200 Connection established\r\nX-Proxy: test\r\n\r\n";
            stream.write_all(answer).await.unwrap();
            let _ = copy_bidirectional(&mut stream, &mut site).await;
        }
        None => {
            let _ = stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await;
        }
    }
}

async fn socks4(mut stream: TcpStream, login: &str, outside: &Outside) {
    let mut head = [0; 8];
    if stream.read_exact(&mut head).await.is_err() || head[..2] != [4, 1] {
        return;
    }
    let mut text = async || {
        let mut text = Vec::new();
        while let Ok(byte @ 1..) = stream.read_u8().await {
            text.push(byte);
        }
        String::from_utf8(text).unwrap()
    };
    let sent = text().await;
    let name = if head[4..7] == [0, 0, 0] {
        text().await
    } else {
        Ipv4Addr::new(head[4], head[5], head[6], head[7]).to_string()
    };
    if sent != login {
        let _ = stream.write_all(&[0, 93, 0, 0, 0, 0, 0, 0]).await;
        return;
    }
    match outside.find(&name) {
        Some(address) => {
            let mut site = TcpStream::connect(address).await.unwrap();
            stream.write_all(&[0, 90, 0, 0, 0, 0, 0, 0]).await.unwrap();
            let _ = copy_bidirectional(&mut stream, &mut site).await;
        }
        None => {
            let _ = stream.write_all(&[0, 91, 0, 0, 0, 0, 0, 0]).await;
        }
    }
}

async fn socks5(
    mut stream: TcpStream,
    login: &str,
    password: &str,
    is_mute: bool,
    outside: &Outside,
) {
    if stream.read_u8().await.ok() != Some(5) {
        let _ = stream.write_all(&[5, 0xff]).await;
        // A connection closed with something unread in it loses the answer as well.
        let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
        return;
    }
    let mut methods = vec![0; stream.read_u8().await.unwrap().into()];
    stream.read_exact(&mut methods).await.unwrap();
    if login.is_empty() {
        stream.write_all(&[5, 0]).await.unwrap();
    } else if methods.contains(&2) {
        stream.write_all(&[5, 2]).await.unwrap();
        if stream.read_u8().await.ok() != Some(1) {
            return;
        }
        let mut field = async || {
            let mut field = vec![0; stream.read_u8().await.unwrap().into()];
            stream.read_exact(&mut field).await.unwrap();
            String::from_utf8(field).unwrap()
        };
        let sent = (field().await, field().await);
        let good = sent == (login.into(), password.into());
        stream.write_all(&[1, u8::from(!good)]).await.unwrap();
        if !good {
            return;
        }
    } else {
        let _ = stream.write_all(&[5, 0xff]).await;
        return;
    }
    let mut head = [0; 3];
    if stream.read_exact(&mut head).await.is_err() {
        return;
    }
    let name = match read_address(&mut stream).await {
        Address::DomainNameAddress(name, _) => name,
        Address::SocketAddress(address) if head[1] == 1 => address.ip().to_string(),
        Address::SocketAddress(_) if is_mute => {
            let _ = stream.read_u8().await;
            return;
        }
        Address::SocketAddress(_) => return relay(stream, outside).await,
    };
    match outside.find(&name) {
        Some(address) => {
            let mut site = TcpStream::connect(address).await.unwrap();
            stream
                .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
                .await
                .unwrap();
            let _ = copy_bidirectional(&mut stream, &mut site).await;
        }
        None => {
            let _ = stream.write_all(&[5, 4, 0, 1, 0, 0, 0, 0, 0, 0]).await;
        }
    }
}

async fn read_address(stream: &mut TcpStream) -> Address {
    Address::read_from(stream).await.unwrap()
}

/// Datagrams of `SOCKS5`. The address in the answer is zeros, as many servers do.
async fn relay(mut stream: TcpStream, outside: &Outside) {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let way_out = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let [high, low] = socket.local_addr().unwrap().port().to_be_bytes();
    stream
        .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, high, low])
        .await
        .unwrap();
    let mut client = None;
    let (mut out, mut back) = (vec![0; 65_536], vec![0; 65_536]);
    loop {
        tokio::select! {
            _ = stream.read_u8() => return,
            Ok((length, from)) = socket.recv_from(&mut out) => {
                client = Some(from);
                assert_eq!(out[..4], [0, 0, 0, 3], "only names are sent");
                let name_end = 5 + usize::from(out[4]);
                let name = String::from_utf8(out[5..name_end].to_vec()).unwrap();
                if let Some(address) = outside.find(&name) {
                    way_out.send_to(&out[name_end + 2..length], address).await.unwrap();
                }
            }
            Ok((length, _)) = way_out.recv_from(&mut back) => {
                let mut packet = vec![0, 0, 0, 1, 93, 184, 216, 34, 0, 80];
                packet.extend(&back[..length]);
                socket.send_to(&packet, client.unwrap()).await.unwrap();
            }
        }
    }
}

fn shadowsocks_server(
    listener: TcpListener,
    datagrams: UdpSocket,
    cipher: Cipher,
    password: &str,
    outside: Outside,
) {
    let kind: CipherKind = cipher.name().parse().unwrap();
    let address = listener.local_addr().unwrap();
    let config = ServerConfig::new(address, password, kind).unwrap();
    let context = Context::new_shared(ServerType::Server);
    let socket: shadowsocks::net::UdpSocket = datagrams.into();
    let socket = ProxySocket::from_socket(UdpSocketType::Server, context.clone(), &config, socket);
    let world = outside.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let outside = world.clone();
            let (context, key) = (context.clone(), config.key().to_vec());
            tokio::spawn(async move {
                let mut stream = ProxyServerStream::from_stream(context, stream, kind, &key);
                let Ok(Address::DomainNameAddress(name, _)) = stream.handshake().await else {
                    return;
                };
                let Some(address) = outside.find(&name) else {
                    return;
                };
                let mut site = TcpStream::connect(address).await.unwrap();
                let _ = copy_bidirectional(&mut stream, &mut site).await;
            });
        }
    });
    tokio::spawn(async move {
        let mut buffer = vec![0; 65_536];
        let (mut answers, mut heard) = (0, HashSet::new());
        loop {
            let Ok((length, from, to, _, control)) = socket.recv_from_with_ctrl(&mut buffer).await
            else {
                continue;
            };
            if let Some(control) = &control {
                let fresh = heard.insert((control.client_session_id, control.packet_id));
                assert!(
                    fresh && control.client_session_id != 0,
                    "a packet looks like a replay"
                );
            }
            let Address::DomainNameAddress(name, _) = to else {
                continue;
            };
            let Some(address) = outside.find(&name) else {
                continue;
            };
            let way_out = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            way_out.send_to(&buffer[..length], address).await.unwrap();
            let (length, _) = way_out.recv_from(&mut buffer).await.unwrap();
            let site = Address::SocketAddress((PUBLIC, 80).into());
            // The library leaves the sessions of 2022 to its user: a server sees the same
            // number for a whole association and answers with it.
            let mut answer = control.unwrap_or_default();
            answers += 1;
            (answer.server_session_id, answer.packet_id) = (7, answers);
            socket
                .send_to_with_ctrl(from, &site, &answer, &buffer[..length])
                .await
                .unwrap();
        }
    });
}

/// The network of this computer as a test arranges it. Writes down every lookup and every
/// connection.
#[derive(Debug, Clone, Default)]
pub struct Spy {
    names: Arc<Mutex<HashMap<String, Vec<IpAddr>>>>,
    /// Where connections to an address of the outside really go.
    leads: Arc<Mutex<HashMap<IpAddr, SocketAddr>>>,
    /// Names whoever asks about waits in vain.
    unanswered: Arc<Mutex<HashSet<String>>>,
    seen: Arc<Mutex<Vec<String>>>,
    is_gone: Arc<AtomicBool>,
}

impl Spy {
    /// This computer goes online from elsewhere from now on.
    pub fn moves(&self) {
        self.is_gone.store(true, Ordering::Relaxed);
    }

    pub fn names(&self, name: &str, addresses: &[IpAddr]) {
        self.names
            .lock()
            .unwrap()
            .insert(name.into(), addresses.to_vec());
    }

    /// From now on nobody says anything about this name.
    pub fn keeps_silent_about(&self, name: &str) {
        self.unanswered.lock().unwrap().insert(name.into());
    }

    pub fn leads(&self, address: IpAddr, to: SocketAddr) {
        self.leads.lock().unwrap().insert(address, to);
    }

    /// What happened since the last question.
    pub fn seen(&self) -> Vec<String> {
        std::mem::take(&mut self.seen.lock().unwrap())
    }

    fn note(&self, text: String) {
        self.seen.lock().unwrap().push(text);
    }
}

impl Dialer for Spy {
    fn lookup<'a>(&'a self, name: &'a str) -> BoxFuture<'a, io::Result<Vec<IpAddr>>> {
        self.note(format!("lookup {name}"));
        if self.unanswered.lock().unwrap().contains(name) {
            return Box::pin(pending());
        }
        let found = self.names.lock().unwrap().get(name).cloned();
        Box::pin(async move { found.ok_or_else(|| io::ErrorKind::NotFound.into()) })
    }

    fn connect(&self, to: SocketAddr) -> BoxFuture<'_, io::Result<TcpStream>> {
        self.note(format!("connect {to}"));
        let to = self
            .leads
            .lock()
            .unwrap()
            .get(&to.ip())
            .copied()
            .unwrap_or(to);
        assert!(to.ip().is_loopback(), "a test went to the internet: {to}");
        Box::pin(TcpStream::connect(to))
    }

    fn datagrams(&self, to: IpAddr) -> BoxFuture<'_, io::Result<UdpSocket>> {
        self.note(format!("datagrams {to}"));
        Box::pin(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)))
    }

    fn is_gone(&self) -> bool {
        self.is_gone.load(Ordering::Relaxed)
    }
}

/// The proxy at `address` as a person would write it down.
pub fn hop(kind: Kind, address: SocketAddr, login: &str, password: &str) -> Hop {
    named_hop(
        kind,
        &address.ip().to_string(),
        address.port(),
        login,
        password,
    )
}

pub fn named_hop(kind: Kind, host: &str, port: u16, login: &str, password: &str) -> Hop {
    let protocol = match kind {
        Kind::Http => Protocol::Http,
        Kind::Https => Protocol::Https {
            server_name: None,
            insecure: true,
        },
        Kind::Socks4 => Protocol::Socks4,
        Kind::Socks5 | Kind::Mute => Protocol::Socks5,
        Kind::Shadowsocks(cipher) => Protocol::Shadowsocks { cipher },
    };
    let proxy = Proxy {
        protocol,
        host: host.parse().unwrap(),
        port: NonZeroU16::new(port).unwrap(),
        login: login.into(),
    };
    Hop {
        proxy,
        password: Secret::new(password.into()),
    }
}

/// Without any proxy, as the `spy` sees it.
pub fn straight(spy: &Spy) -> Arc<Route> {
    straight_past(spy, None)
}

/// The same with the ways past the filters of a provider.
pub fn straight_past(spy: &Spy, slips: Option<Arc<Slips>>) -> Arc<Route> {
    let spy = spy.clone();
    let begin: Straight = Arc::new(move |_| Arc::new(spy.clone()));
    Arc::new(Route::straight(begin, slips))
}

pub fn through(spy: &Spy, hops: Vec<Hop>) -> Arc<Route> {
    Arc::new(Route::through(hops, Arc::new(spy.clone())).unwrap())
}

pub fn entrance(route: &Arc<Route>) -> Entrance {
    entrance_with(route, limits())
}

pub fn limits() -> Limits {
    Limits::new(Arc::new(Semaphore::new(Limits::CONNECTIONS_EVERYWHERE)))
}

pub fn entrance_with(route: &Arc<Route>, limits: Limits) -> Entrance {
    let listener = hp_platform::net::listen_on_loopback(0).unwrap();
    let probes = Outside::unwatched();
    let opening = Opening {
        datagrams: true,
        ..Opening::default()
    };
    Entrance::open(listener, Arc::clone(route), opening, &probes, limits).unwrap()
}

/// A browser at the door: says hello, asks for `name` and gets a connection or the code of
/// the refusal.
pub async fn browse(entrance: &Entrance, name: &str, port: u16) -> Result<TcpStream, u8> {
    let mut request = vec![5, 1, 0];
    match name.parse::<IpAddr>() {
        Ok(IpAddr::V4(address)) => {
            request.push(1);
            request.extend(address.octets());
        }
        Ok(IpAddr::V6(address)) => {
            request.push(4);
            request.extend(address.octets());
        }
        Err(_) => {
            request.extend([3, u8::try_from(name.len()).unwrap()]);
            request.extend(name.as_bytes());
        }
    }
    request.extend(port.to_be_bytes());
    ask(entrance.port(), &request)
        .await
        .map(|(stream, _)| stream)
}

/// Sends a request after the greeting. Returns the connection and the port in the answer.
pub async fn ask(port: u16, request: &[u8]) -> Result<(TcpStream, u16), u8> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    stream.write_all(&[5, 1, 0]).await.unwrap();
    let mut hello = [0; 2];
    stream.read_exact(&mut hello).await.unwrap();
    assert_eq!(hello, [5, 0]);
    stream.write_all(request).await.unwrap();
    let mut answer = [0; 10];
    stream.read_exact(&mut answer).await.unwrap();
    assert_eq!((answer[0], answer[2], answer[3]), (5, 0, 1));
    let bound = u16::from_be_bytes([answer[8], answer[9]]);
    if answer[1] == 0 {
        Ok((stream, bound))
    } else {
        Err(answer[1])
    }
}

/// Says `text` and expects to hear it back.
pub async fn talk(stream: &mut (impl AsyncRead + AsyncWrite + Unpin), text: &[u8]) {
    stream.write_all(text).await.unwrap();
    let mut heard = vec![0; text.len()];
    stream.read_exact(&mut heard).await.unwrap();
    assert_eq!(heard, text);
}

/// How often the computer has been carried to another place.
static JOURNEYS: AtomicUsize = AtomicUsize::new(0);

/// Every straight way that is open now has lost its address.
pub fn carry_away() {
    JOURNEYS.fetch_add(1, Ordering::Relaxed);
}

/// Where [`Outside::tells`] has written what names mean.
static ATLAS: OnceLock<PathBuf> = OnceLock::new();

/// From now on the straight ways of this process find names in the `file`, and none elsewhere.
pub fn read_names_in(file: PathBuf) {
    let _ = ATLAS.set(file);
}

/// The names of the atlas, each at a public address of its own.
fn atlas() -> Vec<(String, IpAddr, SocketAddr)> {
    let text = ATLAS
        .get()
        .and_then(|file| std::fs::read_to_string(file).ok());
    let text = text.unwrap_or_default();
    let lines = text.lines().zip(1_u8..);
    lines
        .filter_map(|(line, number)| {
            let (name, address) = line.split_once(' ')?;
            let public = Ipv4Addr::new(93, 184, 216, number).into();
            Some((name.to_owned(), public, address.parse().ok()?))
        })
        .collect()
}

/// The network of this computer until somebody carries it away.
#[derive(Debug)]
struct Movable {
    dialer: System,
    began_at: usize,
}

/// A straight way for [`crate::worker::run_with`] that heeds [`carry_away`].
pub fn movable(_: bool) -> Arc<dyn Dialer> {
    Arc::new(Movable {
        dialer: System,
        began_at: JOURNEYS.load(Ordering::Relaxed),
    })
}

impl Dialer for Movable {
    fn lookup<'a>(&'a self, name: &'a str) -> BoxFuture<'a, io::Result<Vec<IpAddr>>> {
        let found = atlas().into_iter().find(|(known, ..)| known == name);
        let found = found.map(|(_, public, _)| vec![public]);
        Box::pin(async move { found.ok_or_else(|| io::ErrorKind::NotFound.into()) })
    }

    fn connect(&self, to: SocketAddr) -> BoxFuture<'_, io::Result<TcpStream>> {
        let place = atlas()
            .into_iter()
            .find(|(_, public, _)| *public == to.ip());
        self.dialer
            .connect(place.map_or(to, |(_, _, address)| address))
    }

    fn datagrams(&self, to: IpAddr) -> BoxFuture<'_, io::Result<UdpSocket>> {
        self.dialer.datagrams(to)
    }

    fn is_gone(&self) -> bool {
        self.began_at != JOURNEYS.load(Ordering::Relaxed)
    }
}
