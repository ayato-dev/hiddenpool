//! Names are looked up inside the tunnel, never by the system: whoever runs the network of this
//! computer must not learn where the profile goes (03 §6.1).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use hickory_proto::op::Message;
use hickory_proto::rr::RecordType;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::timeout;

use super::random;
use super::stack::Stack;
use crate::names::{Answer, Known, answer, question};

const PORT: u16 = 53;
/// Asked when the tunnel names no servers of its own.
const USUAL: [IpAddr; 2] = [
    IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
    IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)),
];
const ANSWERS: Duration = Duration::from_secs(2);
const TRIES: usize = 2;
const LONGEST: usize = 4096;

pub struct Names {
    stack: Arc<Stack>,
    servers: Vec<IpAddr>,
    kinds: Vec<RecordType>,
    known: Known,
}

impl Names {
    /// `reaches` tells whether the tunnel leads to an address.
    pub fn new(stack: Arc<Stack>, own: &[IpAddr], reaches: impl Fn(IpAddr) -> bool) -> Self {
        let within = |servers: &[IpAddr]| -> Vec<IpAddr> {
            servers
                .iter()
                .copied()
                .filter(|server| reaches(*server))
                .collect()
        };
        let mut servers = within(own);
        if servers.is_empty() {
            servers = within(&USUAL);
        }
        let mut kinds = vec![RecordType::A];
        // Any address of the internet will do to ask about IPv6.
        if reaches([0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111].into()) {
            kinds.push(RecordType::AAAA);
        }
        Self {
            stack,
            servers,
            kinds,
            known: Known::default(),
        }
    }

    /// The addresses of a name, IPv4 first. Empty when there is no such name.
    pub async fn look_up(&self, name: &str) -> Vec<IpAddr> {
        if let Some(found) = self.known.get(name) {
            return found;
        }
        let asked = self
            .kinds
            .iter()
            .map(|kind| self.ask_everybody(name, *kind));
        let answers = futures::future::join_all(asked).await;
        self.known.put(name, answers.into_iter().flatten())
    }

    async fn ask_everybody(&self, name: &str, kind: RecordType) -> Option<Answer> {
        for _ in 0..TRIES {
            for server in &self.servers {
                let server = SocketAddr::new(*server, PORT);
                let asked = timeout(ANSWERS, self.ask(server, name, kind)).await;
                if let Ok(Some(answer)) = asked {
                    return Some(answer);
                }
            }
        }
        None
    }

    async fn ask(&self, server: SocketAddr, name: &str, kind: RecordType) -> Option<Answer> {
        let id = u16::from_le_bytes(random());
        let question = question(id, name, kind)?;

        let letters = self.stack.datagrams().ok()?;
        letters.send(server, &question);
        let mut buffer = vec![0; LONGEST];
        let mut message = loop {
            let (length, from) = letters.receive(&mut buffer).await;
            let message = Message::from_vec(&buffer[..length]).ok();
            // Anybody may send a datagram; only the answer to this question counts.
            if let Some(message) = message
                && from == server
                && message.metadata.id == id
            {
                break message;
            }
        };
        if message.metadata.truncation {
            message = self.ask_at_length(server, &question).await?;
        }
        answer(&message)
    }

    /// Over TCP, where an answer may have any length.
    async fn ask_at_length(&self, server: SocketAddr, question: &[u8]) -> Option<Message> {
        let mut connection = self.stack.connect(server).await.ok()?;
        let length = u16::try_from(question.len()).ok()?;
        connection.write_all(&length.to_be_bytes()).await.ok()?;
        connection.write_all(question).await.ok()?;
        let mut answer = vec![0; connection.read_u16().await.ok()?.into()];
        connection.read_exact(&mut answer).await.ok()?;
        Message::from_vec(&answer).ok()
    }
}
