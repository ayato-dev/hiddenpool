//! Names of sites for the straight way, and for the judge of those a proxy of this computer looks
//! up. The system asks every network this computer is in, the one beside a VPN as well, and sites
//! see who has asked them: that is what they call a DNS leak. So only the servers of the network
//! the pages go by are asked. Where it names none, a public service is asked over HTTPS, by the
//! very same way.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use futures::StreamExt as _;
use futures::future::{BoxFuture, join_all};
use futures::stream::FuturesUnordered;
use hickory_proto::op::{Message, MessageType, OpCode, Query, ResponseCode};
use hickory_proto::rr::{Name, RData, RecordType};
use hp_platform::sync::lock;
use http_body_util::{BodyExt as _, Full, Limited};
use hyper::body::Bytes;
use hyper::client::conn::http2::{self, SendRequest};
use hyper::{Request, StatusCode, header};
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::{Instant, sleep, timeout};

use crate::dial::Dialer;
use crate::tls::{self, Trust};
use crate::tunnel::random;
use crate::{Route, Stream};
use hp_domain::host::Host;

/// How long an answer is remembered, whatever it says itself.
const LIVES: (u32, u32) = (10, 600);
/// More names than this are forgotten at once.
const MOST_KNOWN: usize = 4096;

const SERVICES: [(&str, Ipv4Addr); 3] = [
    ("cloudflare-dns.com", Ipv4Addr::new(1, 1, 1, 1)),
    ("dns.google", Ipv4Addr::new(8, 8, 8, 8)),
    ("dns.quad9.net", Ipv4Addr::new(9, 9, 9, 9)),
];
/// How long one of them has before the next one is tried as well.
const HEAD_START: Duration = Duration::from_millis(400);
const ANSWERS: Duration = Duration::from_secs(4);
/// How often a server, or all services together, are asked about what is still not known.
const TRIES: usize = 2;
/// Where none of them can be reached, they are left alone for a while.
const SILENCE: Duration = Duration::from_secs(60);
const LONGEST: usize = 64 * 1024;

/// How long a server of the network itself has for an answer.
const NEAR_ANSWERS: Duration = Duration::from_millis(1500);
/// More does not come in one datagram.
pub const LARGEST: usize = 4096;

/// What a server has said: the addresses and for how many seconds they are good.
type Answer = (Vec<IpAddr>, u32);

fn question(id: u16, name: &Name, kind: RecordType) -> Option<Vec<u8>> {
    let mut question = Message::new(id, MessageType::Query, OpCode::Query);
    question.metadata.recursion_desired = true;
    question.add_query(Query::query(name.clone(), kind));
    question.to_vec().ok()
}

/// Whether a VPN client gives such addresses out instead of the real ones, which it alone knows.
fn is_stand_in(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(ip) if ip.octets()[0] == 198 && ip.octets()[1] & 0xfe == 18)
}

/// `None` when the server has said nothing useful, so that another one is asked. No addresses:
/// there is no such name.
fn answer(message: &Message) -> Option<Answer> {
    match message.metadata.response_code {
        ResponseCode::NoError | ResponseCode::NXDomain => {}
        _ => return None,
    }
    let lives = message.answers.iter().map(|record| record.ttl).min();
    let found = message
        .answers
        .iter()
        .filter_map(|record| match &record.data {
            RData::A(ip) => Some(IpAddr::V4(ip.0)),
            RData::AAAA(ip) => Some(IpAddr::V6(ip.0)),
            _ => None,
        });
    let found: Vec<IpAddr> = found.collect();
    if found.iter().any(|ip| is_stand_in(*ip)) {
        return None;
    }
    Some((found, lives.unwrap_or_default()))
}

/// The network the servers for names are in: that of this computer, or one inside of a tunnel or
/// behind a proxy.
pub trait Network: Sync {
    /// Sends the `question` in a datagram and waits for the answer of this very server to the
    /// question `id`.
    fn write<'a>(
        &'a self,
        server: SocketAddr,
        id: u16,
        question: &'a [u8],
    ) -> BoxFuture<'a, io::Result<Message>>;
    fn call(&self, server: SocketAddr) -> BoxFuture<'_, io::Result<Stream>>;
}

/// The message in `bytes`, if it is about the question `id`.
pub fn read(id: u16, bytes: &[u8]) -> Option<Message> {
    let message = Message::from_vec(bytes).ok();
    message.filter(|message| message.metadata.id == id)
}

/// Asks a server as every computer does. `None`: it is silent.
async fn exchange(
    network: &dyn Network,
    server: SocketAddr,
    name: &Name,
    kind: RecordType,
) -> Option<Message> {
    let id = u16::from_le_bytes(random());
    let question = question(id, name, kind)?;
    let message = network.write(server, id, &question).await.ok()?;
    if !message.metadata.truncation {
        return Some(message);
    }
    // Over TCP an answer may have any length.
    let mut stream = network.call(server).await.ok()?;
    let length = u16::try_from(question.len()).ok()?;
    stream.write_all(&length.to_be_bytes()).await.ok()?;
    stream.write_all(&question).await.ok()?;
    let mut whole = vec![0; stream.read_u16().await.ok()?.into()];
    stream.read_exact(&mut whole).await.ok()?;
    read(id, &whole)
}

/// The search for the addresses of one name, and what has come of it so far.
pub struct Search {
    name: Name,
    /// The kinds of addresses nobody has told about yet.
    missing: Vec<RecordType>,
    answers: Vec<Answer>,
}

impl Search {
    /// `None`: no server knows names like this.
    pub fn new(name: &str, has_six: bool) -> Option<Self> {
        let kinds = [Some(RecordType::A), has_six.then_some(RecordType::AAAA)];
        Some(Self {
            name: Name::from_ascii(format!("{name}.")).ok()?,
            missing: kinds.into_iter().flatten().collect(),
            answers: Vec::new(),
        })
    }

    /// Asks about everything that is missing at once. `false`: nobody has said a word.
    async fn ask<F>(&mut self, ask: impl Fn(Name, RecordType) -> F) -> bool
    where
        F: Future<Output = Option<Message>>,
    {
        let asked = self
            .missing
            .iter()
            .map(|kind| ask(self.name.clone(), *kind));
        let told = join_all(asked).await;
        let is_heard = told.iter().any(Option::is_some);
        for (kind, message) in std::mem::take(&mut self.missing).into_iter().zip(told) {
            match message.as_ref().and_then(answer) {
                Some(answer) => self.answers.push(answer),
                None => self.missing.push(kind),
            }
        }
        is_heard
    }

    /// Asks the servers one after another, and all of them again, until there is enough.
    /// `false`: nobody has said a word.
    pub async fn ask_servers(
        &mut self,
        network: &dyn Network,
        servers: &[SocketAddr],
        patience: Duration,
    ) -> bool {
        let mut is_heard = false;
        for server in servers.iter().cycle().take(servers.len() * TRIES) {
            let ask = |name, kind| async move {
                let asked = exchange(network, *server, &name, kind);
                timeout(patience, asked).await.ok().flatten()
            };
            is_heard |= self.ask(ask).await;
            if self.is_enough() {
                break;
            }
        }
        is_heard
    }

    /// There are addresses, or it is known that there are none.
    fn is_enough(&self) -> bool {
        self.missing.is_empty() || self.answers.iter().any(|(found, _)| !found.is_empty())
    }
}

/// The names that have been asked about lately.
#[derive(Debug, Default)]
pub struct Known(Mutex<HashMap<String, (Vec<IpAddr>, Instant)>>);

impl Known {
    fn names(&self) -> MutexGuard<'_, HashMap<String, (Vec<IpAddr>, Instant)>> {
        lock(&self.0)
    }

    pub fn get(&self, name: &str) -> Option<Vec<IpAddr>> {
        let (found, until) = self.names().get(name).cloned()?;
        (Instant::now() < until).then_some(found)
    }

    /// Puts the answers about one name together and remembers them.
    pub fn put(&self, name: &str, search: Search) -> Vec<IpAddr> {
        let (mut found, mut lives) = (Vec::new(), LIVES.1);
        for (addresses, seconds) in search.answers {
            if !addresses.is_empty() {
                lives = lives.min(seconds.max(LIVES.0));
                found.extend(addresses);
            }
        }
        if !found.is_empty() {
            let mut names = self.names();
            if names.len() >= MOST_KNOWN {
                names.clear();
            }
            let until = Instant::now() + Duration::from_secs(lives.into());
            names.insert(name.to_owned(), (found.clone(), until));
        }
        found
    }
}

/// An open connection to one of the services.
#[derive(Clone)]
struct Line {
    service: String,
    sender: SendRequest<Full<Bytes>>,
}

/// The connection to one of the services.
#[derive(Default)]
struct Services {
    line: Option<Line>,
    silent_until: Option<Instant>,
    is_heard: bool,
}

/// The servers of the network.
#[derive(Debug, Default)]
struct Near {
    silent_until: Option<Instant>,
    heard_at: Option<Instant>,
}

impl Near {
    fn is_resting(&self) -> bool {
        self.silent_until
            .is_some_and(|until| Instant::now() < until)
    }
}

/// Nobody has said where a name leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Silence {
    /// Others are told about.
    OfOne,
    /// Nobody has ever told about any here.
    OfAll,
}

pub struct Names {
    /// Of the network the pages go by.
    near: Vec<SocketAddr>,
    /// These servers may lie, so they are asked only where nobody else answers.
    are_near_last: bool,
    services: Vec<(String, SocketAddr)>,
    trust: Trust,
    known: Known,
    /// Whoever asks while a connection is being opened waits for the same one.
    services_now: tokio::sync::Mutex<Services>,
    near_now: Mutex<Near>,
}

impl std::fmt::Debug for Names {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Names").finish_non_exhaustive()
    }
}

impl Names {
    /// `near`: the servers of the network the pages go by.
    pub fn new(near: Vec<IpAddr>) -> Self {
        let services = SERVICES.map(|(name, ip)| (name.to_owned(), (ip, 443).into()));
        let near = near.into_iter().map(|ip| (ip, 53).into()).collect();
        Self {
            near,
            ..Self::of(services.into(), Trust::System)
        }
    }

    /// Like [`Names::new`], where the provider may keep the names of sites back. The services are
    /// called by their addresses: their own names would stand in the first words to them.
    pub fn past_filters(near: Vec<IpAddr>) -> Self {
        let services = SERVICES.map(|(_, ip)| (ip.to_string(), (ip, 443).into()));
        Self {
            services: services.into(),
            are_near_last: true,
            ..Self::new(near)
        }
    }

    pub fn of(services: Vec<(String, SocketAddr)>, trust: Trust) -> Self {
        Self {
            near: Vec::new(),
            are_near_last: false,
            services,
            trust,
            known: Known::default(),
            services_now: tokio::sync::Mutex::default(),
            near_now: Mutex::default(),
        }
    }

    /// The addresses of a name. Where nobody has ever answered, the system is asked `otherwise`,
    /// if there is no VPN: it would ask the networks beside a VPN as well.
    pub async fn look_up(
        &self,
        dialer: &dyn Dialer,
        name: &str,
        has_six: bool,
        otherwise: Option<&dyn Dialer>,
    ) -> io::Result<Vec<IpAddr>> {
        match (self.ask(&dialer, name, has_six).await, otherwise) {
            (Ok(found), _) => Ok(found),
            (Err(Silence::OfAll), Some(system)) => system.lookup(name).await,
            (Err(_), _) => Err(io::ErrorKind::NotFound.into()),
        }
    }

    /// What the servers say, asked by this `network`. Empty when there is no such name.
    pub async fn ask(
        &self,
        network: &dyn Network,
        name: &str,
        has_six: bool,
    ) -> Result<Vec<IpAddr>, Silence> {
        if let Some(found) = self.known.get(name) {
            return Ok(found);
        }
        let mut search = Search::new(name, has_six).ok_or(Silence::OfOne)?;
        let are_near_resting = self.near().is_resting();
        let is_later = self.are_near_last || are_near_resting;
        if !is_later {
            self.ask_near(network, &mut search).await;
        }
        if !search.is_enough() {
            let is_told = self.ask_services(network, &mut search).await;
            // Whoever has answered before is asked all the same when nobody else is there: the
            // whole network may have been away for a moment.
            let may_answer = !are_near_resting || self.near().heard_at.is_some();
            if !is_told && is_later && may_answer {
                self.ask_near(network, &mut search).await;
            }
        }
        if search.is_enough() {
            return Ok(self.known.put(name, search));
        }
        let is_heard = self.near().heard_at.is_some() || self.services_now.lock().await.is_heard;
        Err(if is_heard {
            Silence::OfOne
        } else {
            Silence::OfAll
        })
    }

    fn near(&self) -> MutexGuard<'_, Near> {
        lock(&self.near_now)
    }

    async fn ask_near(&self, network: &dyn Network, search: &mut Search) {
        if self.near.is_empty() {
            return;
        }
        let asked = search.ask_servers(network, &self.near, NEAR_ANSWERS);
        let is_heard = asked.await;
        let (mut near, now) = (self.near(), Instant::now());
        if is_heard {
            near.heard_at = Some(now);
        } else if near.heard_at.is_none_or(|heard| now - heard >= SILENCE) {
            // They answer about other names: this one is at fault, not they.
            near.silent_until = Some(now + SILENCE);
        }
    }

    /// `false`: none of them has said a word.
    async fn ask_services(&self, network: &dyn Network, search: &mut Search) -> bool {
        let mut is_told = false;
        for _ in 0..TRIES {
            let Some(line) = self.line(network).await else {
                break;
            };
            let is_heard = search.ask(|name, kind| line.ask(name, kind)).await;
            let mut state = self.services_now.lock().await;
            is_told |= is_heard;
            if is_heard {
                state.is_heard = true;
            } else {
                // The connection may have died without a word. The next try opens another one.
                state.line = None;
            }
            if search.is_enough() {
                break;
            }
        }
        is_told
    }

    async fn line(&self, network: &dyn Network) -> Option<Line> {
        let mut state = self.services_now.lock().await;
        if let Some(line) = state.line.clone().filter(|line| !line.sender.is_closed()) {
            return Some(line);
        }
        if state
            .silent_until
            .is_some_and(|until| Instant::now() < until)
        {
            return None;
        }
        state.line = self.open_first(network).await;
        let is_anybody_there = state.is_heard || self.near().heard_at.is_some();
        state.silent_until = (state.line.is_none() && !is_anybody_there).then(|| {
            tracing::warn!("no public service tells the names of sites here");
            Instant::now() + SILENCE
        });
        state.line.clone()
    }

    /// To the service that answers first.
    async fn open_first(&self, network: &dyn Network) -> Option<Line> {
        let services = self.services.iter().zip(0_u32..);
        let mut lines: FuturesUnordered<_> = services
            .map(|((service, address), turn)| async move {
                sleep(HEAD_START * turn).await;
                let line = Line::open(network, service, *address, self.trust);
                timeout(ANSWERS, line).await.ok().flatten()
            })
            .collect();
        while let Some(line) = lines.next().await {
            if line.is_some() {
                return line;
            }
        }
        None
    }
}

/// The network of this computer.
impl Network for &dyn Dialer {
    fn write<'a>(
        &'a self,
        server: SocketAddr,
        id: u16,
        question: &'a [u8],
    ) -> BoxFuture<'a, io::Result<Message>> {
        Box::pin(async move {
            let socket = self.datagrams(server.ip()).await?;
            // From now on nobody else's datagrams come in.
            socket.connect(server).await?;
            socket.send(question).await?;
            let mut buffer = vec![0; LARGEST];
            loop {
                let length = socket.recv(&mut buffer).await?;
                if let Some(message) = read(id, &buffer[..length]) {
                    return Ok(message);
                }
            }
        })
    }

    fn call(&self, server: SocketAddr) -> BoxFuture<'_, io::Result<Stream>> {
        Box::pin(async move { Ok(Box::new(self.connect(server).await?) as Stream) })
    }
}

/// The network at the other end of a route.
impl Network for Route {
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
            let stream = self.connect(&server.into()).await;
            stream.map_err(|_| io::ErrorKind::NetworkUnreachable.into())
        })
    }
}

impl Line {
    async fn open(
        network: &dyn Network,
        service: &str,
        address: SocketAddr,
        trust: Trust,
    ) -> Option<Self> {
        let stream = network.call(address).await.ok()?;
        let connector = tls::speaking(trust, &[b"h2"]).ok()?;
        let name: Host = service.parse().ok()?;
        let stream = tls::wrap(&connector, &name, stream).await.ok()?;
        let handshake = http2::handshake(TokioExecutor::new(), TokioIo::new(stream));
        let (sender, connection) = handshake.await.ok()?;
        // Ends when nobody can ask by it any more.
        tokio::spawn(connection);
        Some(Self {
            service: service.to_owned(),
            sender,
        })
    }

    async fn ask(&self, name: Name, kind: RecordType) -> Option<Message> {
        const MESSAGE: &str = "application/dns-message";
        // The same question is the same request, whoever asks it (RFC 8484).
        let question = question(0, &name, kind)?;
        let request = Request::post(format!("https://{}/dns-query", self.service))
            .header(header::CONTENT_TYPE, MESSAGE)
            .header(header::ACCEPT, MESSAGE)
            .body(Full::new(Bytes::from(question)))
            .ok()?;
        let mut sender = self.sender.clone();
        let talk = async {
            let response = sender.send_request(request).await.ok()?;
            let is_good = response.status() == StatusCode::OK;
            let body = Limited::new(response.into_body(), LONGEST).collect().await;
            let message = Message::from_vec(&body.ok()?.to_bytes()).ok();
            message.filter(|_| is_good)
        };
        timeout(ANSWERS, talk).await.ok().flatten()
    }
}

#[cfg(test)]
pub mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use hickory_proto::rr::Record;
    use hickory_proto::rr::rdata::A;
    use hyper::Response;
    use hyper::service::service_fn;
    use tokio::net::{TcpListener, TcpStream, UdpSocket};
    use tokio::task::JoinHandle;
    use tokio_rustls::TlsAcceptor;
    use tokio_rustls::rustls::ServerConfig;
    use tokio_rustls::rustls::pki_types::PrivatePkcs8KeyDer;

    use super::*;
    use crate::dial::System;

    const SITE: Ipv4Addr = Ipv4Addr::new(93, 184, 216, 34);
    /// Leads to the router of the home network.
    pub const HOME: &str = "home.test";
    /// There is no such name.
    pub const NOBODY: &str = "nobody.test";

    /// The network of this computer. Counts what the system is asked.
    #[derive(Debug, Default)]
    struct Computer(AtomicUsize);

    impl Dialer for Computer {
        fn lookup<'a>(&'a self, _: &'a str) -> BoxFuture<'a, io::Result<Vec<IpAddr>>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Box::pin(async { Ok(vec![Ipv4Addr::LOCALHOST.into()]) })
        }

        fn connect(&self, to: SocketAddr) -> BoxFuture<'_, io::Result<TcpStream>> {
            Box::pin(TcpStream::connect(to))
        }

        fn datagrams(&self, _: IpAddr) -> BoxFuture<'_, io::Result<UdpSocket>> {
            Box::pin(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)))
        }
    }

    async fn reply(request: Request<hyper::body::Incoming>) -> io::Result<Response<Full<Bytes>>> {
        let asked = request
            .into_body()
            .collect()
            .await
            .map_err(io::Error::other)?;
        let reply = answer_to(&asked.to_bytes())?;
        Ok(Response::new(Full::new(Bytes::from(reply))))
    }

    /// Every site is at the same address, but for a few odd ones.
    fn answer_to(asked: &[u8]) -> io::Result<Vec<u8>> {
        let asked = Message::from_vec(asked).map_err(io::Error::other)?;
        let query = asked.queries[0].clone();
        let mut reply = Message::new(asked.metadata.id, MessageType::Response, OpCode::Query);
        let ip = match query.name().to_ascii().trim_end_matches('.') {
            "broken.test" => {
                reply.metadata.response_code = ResponseCode::ServFail;
                None
            }
            NOBODY => None,
            HOME => Some(Ipv4Addr::new(192, 168, 1, 1)),
            _ => Some(SITE),
        };
        if let Some(ip) = ip.filter(|_| query.query_type() == RecordType::A) {
            let site = RData::A(A(ip));
            reply.add_answer(Record::from_rdata(query.name().clone(), 60, site));
        }
        reply.to_vec().map_err(io::Error::other)
    }

    /// The servers of the network, and nobody else who could be asked.
    fn only_near(router: &UdpSocket) -> Names {
        let nobody = ("dns.test".to_owned(), (Ipv4Addr::LOCALHOST, 9).into());
        Names {
            near: vec![router.local_addr().unwrap()],
            ..Names::of(vec![nobody], Trust::Anything)
        }
    }

    /// A service that says that every site is at the same address.
    pub async fn service() -> (SocketAddr, JoinHandle<()>) {
        let own = rcgen::generate_simple_self_signed(["dns.test".to_owned()]).unwrap();
        let key = PrivatePkcs8KeyDer::from(own.signing_key.serialize_der());
        let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![own.cert.der().clone()], key.into());
        let mut config = config.unwrap();
        config.alpn_protocols = vec![b"h2".to_vec()];
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let works = tokio::spawn(async move {
            // One guest is enough, and it is gone together with the service.
            let (stream, _) = listener.accept().await.unwrap();
            let stream = TokioIo::new(acceptor.accept(stream).await.unwrap());
            let speaks = hyper::server::conn::http2::Builder::new(TokioExecutor::new());
            let _ = speaks.serve_connection(stream, service_fn(reply)).await;
        });
        (address, works)
    }

    #[tokio::test]
    async fn the_system_is_never_asked_where_a_service_answers() {
        let (address, works) = service().await;
        let names = Names::of(vec![("dns.test".to_owned(), address)], Trust::Anything);
        let computer = Computer::default();
        let ask = |name| names.look_up(&computer, name, true, Some(&computer));
        assert_eq!(ask("shop.test").await.unwrap(), [IpAddr::V4(SITE)]);
        works.abort();
        let _ = works.await;
        // What is known stays known, and the rest is not found instead of leaking.
        assert_eq!(ask("shop.test").await.unwrap(), [IpAddr::V4(SITE)]);
        assert!(ask("other.test").await.is_err());
        assert_eq!(computer.0.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn the_network_of_the_pages_is_asked_first() {
        let router = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let names = only_near(&router);
        let answers = async {
            let mut buffer = [0; 512];
            for _ in 0..2 {
                let (length, from) = router.recv_from(&mut buffer).await.unwrap();
                let reply = answer_to(&buffer[..length]).unwrap();
                router.send_to(&reply, from).await.unwrap();
            }
        };
        let computer = Computer::default();
        let asks = names.look_up(&computer, "shop.test", true, Some(&computer));
        let (found, ()) = tokio::join!(asks, answers);
        assert_eq!(found.unwrap(), [IpAddr::V4(SITE)]);
        assert_eq!(computer.0.load(Ordering::Relaxed), 0);
    }

    /// The answer about IPv6 says nothing of IPv4.
    #[tokio::test]
    async fn an_answer_that_was_lost_is_asked_for_again() {
        let router = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let names = only_near(&router);
        let answers = async {
            let (mut buffer, mut lost) = ([0; 512], 0);
            loop {
                let (length, from) = router.recv_from(&mut buffer).await.unwrap();
                let asked = Message::from_vec(&buffer[..length]).unwrap();
                if lost == 0 && asked.queries[0].query_type() == RecordType::A {
                    lost += 1;
                    continue;
                }
                let reply = answer_to(&buffer[..length]).unwrap();
                router.send_to(&reply, from).await.unwrap();
            }
        };
        let computer = Computer::default();
        tokio::select! {
            found = names.look_up(&computer, "shop.test", true, Some(&computer)) => {
                assert_eq!(found.unwrap(), [IpAddr::V4(SITE)]);
            }
            () = answers => {}
        }
    }

    /// Whoever cannot tell about one name is asked about the next one all the same.
    #[tokio::test]
    async fn a_name_that_fails_does_not_silence_the_others() {
        let router = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let names = only_near(&router);
        let answers = async {
            let mut buffer = [0; 512];
            loop {
                let (length, from) = router.recv_from(&mut buffer).await.unwrap();
                // Its own servers are gone, and this one still waits for them.
                if buffer[..length].windows(4).any(|part| part == b"dead") {
                    continue;
                }
                let reply = answer_to(&buffer[..length]).unwrap();
                router.send_to(&reply, from).await.unwrap();
            }
        };
        let computer = Computer::default();
        let asks = async {
            let ask = |name| names.look_up(&computer, name, true, Some(&computer));
            assert_eq!(ask("other.test").await.unwrap(), [IpAddr::V4(SITE)]);
            // A browser takes the second one, and no server does.
            for name in ["broken.test", "a!b.test", "dead.test"] {
                assert!(ask(name).await.is_err(), "{name}");
            }
            assert_eq!(ask("shop.test").await.unwrap(), [IpAddr::V4(SITE)]);
        };
        tokio::select! {
            () = asks => {}
            () = answers => {}
        }
        assert_eq!(computer.0.load(Ordering::Relaxed), 0);
    }

    /// The network was away for a moment, and with it everybody who could be asked.
    #[tokio::test]
    async fn names_are_found_as_soon_as_the_network_is_back() {
        let router = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let names = only_near(&router);
        let computer = Computer::default();
        let ask = |name| names.look_up(&computer, name, false, Some(&computer));
        let answers = async {
            let mut buffer = [0; 512];
            loop {
                let (length, from) = router.recv_from(&mut buffer).await.unwrap();
                let reply = answer_to(&buffer[..length]).unwrap();
                router.send_to(&reply, from).await.unwrap();
            }
        };
        let found = tokio::select! {
            found = ask("shop.test") => found,
            () = answers => unreachable!(),
        };
        assert_eq!(found.unwrap(), [IpAddr::V4(SITE)]);
        names.near().heard_at = Instant::now().checked_sub(SILENCE);
        assert!(ask("other.test").await.is_err());
        assert!(names.near().is_resting());
        let mut buffer = [0; 512];
        while router.try_recv(&mut buffer).is_ok() {}
        let answers = async {
            let (length, from) = router.recv_from(&mut buffer).await.unwrap();
            let reply = answer_to(&buffer[..length]).unwrap();
            router.send_to(&reply, from).await.unwrap();
        };
        let (found, ()) = tokio::join!(ask("other.test"), answers);
        assert_eq!(found.unwrap(), [IpAddr::V4(SITE)]);
    }

    /// Only the client behind the name of the site knows what such an address means.
    #[test]
    fn an_address_that_stands_for_another_one_is_no_answer() {
        let about = |ip: [u8; 4]| {
            let mut told = Message::new(0, MessageType::Response, OpCode::Query);
            let name = Name::from_ascii("shop.test.").unwrap();
            let site = RData::A(A(ip.into()));
            told.add_answer(Record::from_rdata(name, 60, site));
            answer(&told)
        };
        assert_eq!(about([198, 18, 0, 5]), None);
        assert_eq!(about([198, 19, 255, 1]), None);
        assert!(about([198, 20, 0, 5]).is_some());
    }

    #[tokio::test]
    async fn an_answer_too_long_for_a_datagram_comes_by_a_connection() {
        let (router, door) = loop {
            let router = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            // For connections somebody else may have the same number.
            if let Ok(door) = TcpListener::bind(router.local_addr().unwrap()).await {
                break (router, door);
            }
        };
        let names = only_near(&router);
        let answers = async {
            let mut buffer = [0; 512];
            let (length, from) = router.recv_from(&mut buffer).await.unwrap();
            let mut short = Message::from_vec(&buffer[..length]).unwrap();
            short.metadata.truncation = true;
            let short = short.to_vec().unwrap();
            router.send_to(&short, from).await.unwrap();
            let (mut stream, _) = door.accept().await.unwrap();
            let length = stream.read_u16().await.unwrap();
            stream
                .read_exact(&mut buffer[..length.into()])
                .await
                .unwrap();
            let whole = answer_to(&buffer[..length.into()]).unwrap();
            stream
                .write_u16(whole.len().try_into().unwrap())
                .await
                .unwrap();
            stream.write_all(&whole).await.unwrap();
        };
        let computer = Computer::default();
        let asks = names.look_up(&computer, "shop.test", false, Some(&computer));
        let (found, ()) = tokio::join!(asks, answers);
        assert_eq!(found.unwrap(), [IpAddr::V4(SITE)]);
    }

    #[tokio::test]
    async fn where_no_service_is_reached_the_system_helps() {
        let nobody = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = nobody.local_addr().unwrap();
        drop(nobody);
        let names = Names::of(vec![("dns.test".to_owned(), address)], Trust::Anything);
        let computer = Computer::default();
        for name in ["printer.test", "wiki.test"] {
            let found = names.look_up(&computer, name, false, Some(&computer)).await;
            assert_eq!(found.unwrap(), [IpAddr::V4(Ipv4Addr::LOCALHOST)]);
        }
        assert_eq!(computer.0.load(Ordering::Relaxed), 2);
        // With a VPN it would ask past it.
        let found = names.look_up(&computer, "shop.test", false, None).await;
        assert!(found.is_err());
        assert_eq!(computer.0.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    #[ignore = "asks the real internet"]
    async fn the_real_services_answer() {
        for (service, ip) in SERVICES {
            let names = Names::of(vec![(service.to_owned(), (ip, 443).into())], Trust::System);
            let computer = Computer::default();
            let found = names
                .look_up(&System, "example.com", true, Some(&computer))
                .await;
            assert!(!found.unwrap().is_empty(), "{service}");
            assert_eq!(computer.0.load(Ordering::Relaxed), 0, "{service}");
        }
    }
}
