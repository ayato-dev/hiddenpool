//! A server of `WireGuard` or `AmneziaWG` on this computer, with an internet of its own behind
//! it: names get addresses there, and the addresses lead to the servers of a test.

use std::collections::HashSet;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey as Public, StaticSecret};
use hickory_proto::op::{Message, MessageType, ResponseCode};
use hickory_proto::rr::rdata::A;
use hickory_proto::rr::{RData, Record, RecordType};
use hp_domain::route::tunnel::{Mask, Peer, PublicKey, Tunnel, TunnelKeys, USUAL_MTU};
use tokio::io::copy_bidirectional;
use tokio_util::sync::{CancellationToken, DropGuard};

use super::{
    Arc, Host, IpAddr, Ipv4Addr, Mutex, NonZeroU16, Outside, Secret, SocketAddr, TcpStream,
    UdpSocket,
};
use crate::tunnel::mask::Wardrobe;
use crate::tunnel::stack::Stack;

/// The server answers questions about names here.
const DNS: Ipv4Addr = Ipv4Addr::new(10, 66, 0, 1);
const PROTOCOL_TCP: u8 = 6;
const PROTOCOL_UDP: u8 = 17;

/// Works until it is dropped.
pub struct Vpn {
    /// What a person has from the server.
    pub written: Tunnel,
    private: [u8; 32],
    shared: [u8; 32],
    _open: DropGuard,
}

impl Vpn {
    /// What the provider gives a person.
    pub fn conf(&self) -> String {
        let base64 = |key: &[u8]| STANDARD.encode(key);
        let peer = &self.written.peers[0];
        format!(
            "[Interface]\nPrivateKey = {}\nAddress = 10.66.0.2/32\nDNS = {DNS}\n\n\
             [Peer]\nPublicKey = {}\nPresharedKey = {}\nEndpoint = {}:{}\n\
             AllowedIPs = 0.0.0.0/0\n",
            base64(&self.private),
            peer.public_key,
            base64(&self.shared),
            peer.host,
            peer.port
        )
    }

    pub fn keys(&self) -> TunnelKeys {
        TunnelKeys {
            private: Secret::new(self.private),
            shared: vec![Some(Secret::new(self.shared))],
        }
    }
}

/// The names of `outside` have addresses in the internet of this server.
#[derive(Clone)]
struct Internet {
    outside: Outside,
    /// The address of a name is its place in this list.
    names: Arc<Mutex<Vec<String>>>,
}

impl Internet {
    fn address(&self, name: &str) -> Option<Ipv4Addr> {
        self.outside.find(name)?;
        let mut names = self.names.lock().unwrap();
        let ix = names
            .iter()
            .position(|known| known == name)
            .unwrap_or_else(|| {
                names.push(name.to_owned());
                names.len() - 1
            });
        Some(Ipv4Addr::new(11, 0, 0, u8::try_from(ix + 1).unwrap()))
    }

    fn leads(&self, ip: IpAddr) -> Option<SocketAddr> {
        let IpAddr::V4(ip) = ip else { return None };
        let ix = usize::from(ip.octets()[3]).checked_sub(1)?;
        let name = self.names.lock().unwrap().get(ix).cloned()?;
        self.outside.names.lock().unwrap().get(&name).copied()
    }

    fn answer(&self, question: &[u8]) -> Option<Vec<u8>> {
        let question = Message::from_vec(question).ok()?;
        let query = question.queries.first()?.clone();
        let name = query.name().to_ascii();
        let mut answer = question;
        answer.metadata.message_type = MessageType::Response;
        match self.address(name.trim_end_matches('.')) {
            Some(ip) if query.query_type() == RecordType::A => {
                let record = Record::from_rdata(query.name().clone(), 60, RData::A(A(ip)));
                answer.answers.push(record);
            }
            Some(_) => {}
            None => answer.metadata.response_code = ResponseCode::NXDomain,
        }
        answer.to_vec().ok()
    }
}

/// A server with one client.
pub async fn vpn(outside: &Outside, mask: Option<Mask>) -> Vpn {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    crate::tunnel::engine::make_room(&socket);
    let address = socket.local_addr().unwrap();
    let [server, private, shared]: [[u8; 32]; 3] = std::array::from_fn(|_| crate::tunnel::random());
    let public = |private: [u8; 32]| Public::from(&StaticSecret::from(private)).to_bytes();
    let written = Tunnel {
        addresses: vec!["10.66.0.2/32".parse().unwrap()],
        dns: vec![DNS.into()],
        mtu: USUAL_MTU,
        peers: vec![Peer {
            public_key: PublicKey(public(server)),
            host: Host::Ip(address.ip()),
            port: NonZeroU16::new(address.port()).unwrap(),
            allowed: vec!["0.0.0.0/0".parse().unwrap()],
            keepalive: 0,
        }],
        mask: mask.clone(),
    };
    let stack = Stack::new(&[DNS.to_string().parse().unwrap()], USUAL_MTU);
    stack.takes_everything();
    let core = Tunn::new(
        StaticSecret::from(server),
        Public::from(public(private)),
        Some(shared),
        None,
        9,
        None,
    );
    let server = Server {
        socket,
        core,
        wardrobe: mask.map(|mask| Wardrobe::new(mask, &public(private), &public(server))),
        stack,
        internet: Internet {
            outside: outside.clone(),
            names: Arc::default(),
        },
        open: HashSet::new(),
        client: None,
    };
    let closing = CancellationToken::new();
    let open = closing.clone().drop_guard();
    let running = Box::pin(server.run());
    tokio::spawn(async move { closing.run_until_cancelled(running).await });
    Vpn {
        written,
        private,
        shared,
        _open: open,
    }
}

struct Server {
    socket: UdpSocket,
    core: Tunn,
    wardrobe: Option<Wardrobe>,
    stack: Arc<Stack>,
    internet: Internet,
    /// Where datagrams are taken already.
    open: HashSet<SocketAddr>,
    client: Option<SocketAddr>,
}

impl Server {
    async fn run(mut self) {
        let (mut datagram, mut buffer) = (vec![0; 65535], vec![0; 65535]);
        let mut again = Duration::from_millis(5);
        loop {
            let stack = Arc::clone(&self.stack);
            tokio::select! {
                Ok((length, from)) = self.socket.recv_from(&mut datagram) => {
                    self.client = Some(from);
                    self.open_packet(&mut datagram[..length], &mut buffer).await;
                }
                () = stack.stirred() => {}
                () = tokio::time::sleep(again) => {}
            }
            let (packets, pause) = self.stack.work();
            for packet in packets {
                if let TunnResult::WriteToNetwork(sealed) =
                    self.core.encapsulate(&packet, &mut buffer)
                {
                    let sealed = sealed.to_vec();
                    self.send(&sealed).await;
                }
            }
            again = pause
                .unwrap_or(Duration::from_millis(50))
                .min(Duration::from_millis(50));
        }
    }

    async fn send(&mut self, packet: &[u8]) {
        let Some(client) = self.client else { return };
        let datagrams = match &mut self.wardrobe {
            Some(wardrobe) => wardrobe.dress(packet),
            None => vec![packet.to_vec()],
        };
        for datagram in datagrams {
            let _ = self.socket.send_to(&datagram, client).await;
        }
    }

    async fn open_packet(&mut self, datagram: &mut [u8], buffer: &mut [u8]) {
        let (start, end) = match &mut self.wardrobe {
            Some(wardrobe) => match wardrobe.undress(datagram) {
                Some(place) => place,
                None => return,
            },
            None => (0, datagram.len()),
        };
        let mut packet = datagram[start..end].to_vec();
        loop {
            match self.core.decapsulate(None, &packet, buffer) {
                TunnResult::WriteToNetwork(answer) => {
                    let answer = answer.to_vec();
                    self.send(&answer).await;
                    packet.clear();
                }
                TunnResult::WriteToTunnelV4(inner, _) => {
                    let inner = inner.to_vec();
                    self.meet(&inner);
                    self.stack.take_in(&inner);
                    return;
                }
                _ => return,
            }
        }
    }

    /// Opens the door a packet knocks on.
    fn meet(&mut self, packet: &[u8]) {
        let header = usize::from(packet[0] & 15) * 4;
        let to = Ipv4Addr::new(packet[16], packet[17], packet[18], packet[19]);
        let port = u16::from_be_bytes([packet[header + 2], packet[header + 3]]);
        let to = SocketAddr::from((to, port));
        let internet = self.internet.clone();
        match packet[9] {
            // The first packet of a connection and nothing else.
            PROTOCOL_TCP if packet[header + 13] & 0x12 == 2 => {
                let Some(site) = internet.leads(to.ip()) else {
                    return;
                };
                let mut connection = self.stack.listen(to);
                tokio::spawn(async move {
                    connection.accepted().await?;
                    let mut site = TcpStream::connect(site).await?;
                    copy_bidirectional(&mut connection, &mut site).await
                });
            }
            PROTOCOL_UDP if self.open.insert(to) => {
                let Ok(letters) = self.stack.letters_to(to) else {
                    return;
                };
                tokio::spawn(async move {
                    let mut buffer = vec![0; 4096];
                    loop {
                        let (length, from) = letters.receive(&mut buffer).await;
                        let answer = if to == SocketAddr::from((DNS, 53)) {
                            internet.answer(&buffer[..length])
                        } else {
                            ask_site(internet.leads(to.ip()), &buffer[..length]).await
                        };
                        if let Some(answer) = answer {
                            letters.send(from, &answer);
                        }
                    }
                });
            }
            _ => {}
        }
    }
}

/// One question, one answer.
async fn ask_site(site: Option<SocketAddr>, question: &[u8]) -> Option<Vec<u8>> {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.ok()?;
    socket.send_to(question, site?).await.ok()?;
    let mut answer = vec![0; 4096];
    let answered = tokio::time::timeout(Duration::from_secs(1), socket.recv(&mut answer)).await;
    answer.truncate(answered.ok()?.ok()?);
    Some(answer)
}
