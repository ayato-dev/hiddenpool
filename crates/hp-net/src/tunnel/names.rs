//! Names are looked up inside the tunnel, never by the system: whoever runs the network of this
//! computer must not learn where the profile goes (03 §6.1).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hickory_proto::op::{Message, MessageType, OpCode, Query, ResponseCode};
use hickory_proto::rr::{Name, RData, RecordType};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::{Instant, timeout};

use super::random;
use super::stack::Stack;

const PORT: u16 = 53;
/// Asked when the tunnel names no servers of its own.
const USUAL: [IpAddr; 2] = [
    IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
    IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)),
];
const ANSWERS: Duration = Duration::from_secs(2);
const TRIES: usize = 2;
const LONGEST: usize = 4096;
/// How long an answer is remembered, whatever it says itself.
const LIVES: (u32, u32) = (10, 600);
/// More names than this are forgotten at once.
const MOST_KNOWN: usize = 4096;

pub struct Names {
    stack: Arc<Stack>,
    servers: Vec<IpAddr>,
    kinds: Vec<RecordType>,
    known: Mutex<HashMap<String, (Vec<IpAddr>, Instant)>>,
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
            known: Mutex::default(),
        }
    }

    /// The addresses of a name, IPv4 first. Empty when there is no such name.
    pub async fn look_up(&self, name: &str) -> Vec<IpAddr> {
        let known = self.known().get(name).cloned();
        if let Some((found, until)) = known
            && Instant::now() < until
        {
            return found;
        }
        let asked = self
            .kinds
            .iter()
            .map(|kind| self.ask_everybody(name, *kind));
        let answers = futures::future::join_all(asked).await;
        let lives = answers.iter().flatten().map(|(_, lives)| *lives).min();
        let found: Vec<IpAddr> = answers
            .into_iter()
            .flatten()
            .flat_map(|(ips, _)| ips)
            .collect();
        if let (Some(lives), false) = (lives, found.is_empty()) {
            let lives = Duration::from_secs(lives.clamp(LIVES.0, LIVES.1).into());
            let mut known = self.known();
            if known.len() >= MOST_KNOWN {
                known.clear();
            }
            known.insert(name.to_owned(), (found.clone(), Instant::now() + lives));
        }
        found
    }

    fn known(&self) -> MutexGuard<'_, HashMap<String, (Vec<IpAddr>, Instant)>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn ask_everybody(&self, name: &str, kind: RecordType) -> Option<(Vec<IpAddr>, u32)> {
        let name = Name::from_ascii(format!("{name}.")).ok()?;
        for _ in 0..TRIES {
            for server in &self.servers {
                let server = SocketAddr::new(*server, PORT);
                let asked = timeout(ANSWERS, self.ask(server, &name, kind)).await;
                if let Ok(Some(answer)) = asked {
                    return Some(answer);
                }
            }
        }
        None
    }

    /// `None` when the server has said nothing useful, so that another one is asked.
    async fn ask(
        &self,
        server: SocketAddr,
        name: &Name,
        kind: RecordType,
    ) -> Option<(Vec<IpAddr>, u32)> {
        let id = u16::from_le_bytes(random());
        let mut question = Message::new(id, MessageType::Query, OpCode::Query);
        question.metadata.recursion_desired = true;
        question.add_query(Query::query(name.clone(), kind));
        let question = question.to_vec().ok()?;

        let letters = self.stack.datagrams().ok()?;
        letters.send(server, &question);
        let mut buffer = vec![0; LONGEST];
        let mut answer = loop {
            let (length, from) = letters.receive(&mut buffer).await;
            let answer = Message::from_vec(&buffer[..length]).ok();
            // Anybody may send a datagram; only the answer to this question counts.
            if let Some(answer) = answer
                && from == server
                && answer.metadata.id == id
            {
                break answer;
            }
        };
        if answer.metadata.truncation {
            answer = self.ask_at_length(server, &question).await?;
        }
        match answer.metadata.response_code {
            ResponseCode::NoError | ResponseCode::NXDomain => {}
            _ => return None,
        }
        let lives = answer.answers.iter().map(|record| record.ttl).min();
        let found = answer
            .answers
            .iter()
            .filter_map(|record| match &record.data {
                RData::A(ip) => Some(IpAddr::V4(ip.0)),
                RData::AAAA(ip) => Some(IpAddr::V6(ip.0)),
                _ => None,
            });
        Some((found.collect(), lives.unwrap_or_default()))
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
