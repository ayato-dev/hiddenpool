//! Names are looked up inside the tunnel, never by the system: whoever runs the network of this
//! computer must not learn where the profile goes (03 §6.1).

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use hickory_proto::op::Message;

use super::stack::Stack;
use crate::Stream;
use crate::names::{Known, LARGEST, Network, Search, read};

const PORT: u16 = 53;
/// Asked when the tunnel names no servers of its own.
const USUAL: [IpAddr; 2] = [
    IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
    IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)),
];
const ANSWERS: Duration = Duration::from_secs(2);

/// Nobody has said whether there is such a name.
pub struct Silence;

pub struct Names {
    stack: Arc<Stack>,
    servers: Vec<SocketAddr>,
    has_six: bool,
    known: Known,
}

impl Names {
    /// `reaches` tells whether the tunnel leads to an address.
    pub fn new(stack: Arc<Stack>, own: &[IpAddr], reaches: impl Fn(IpAddr) -> bool) -> Self {
        let within = |servers: &[IpAddr]| -> Vec<SocketAddr> {
            let servers = servers.iter().filter(|server| reaches(**server));
            servers.map(|server| (*server, PORT).into()).collect()
        };
        let mut servers = within(own);
        if servers.is_empty() {
            servers = within(&USUAL);
        }
        Self {
            stack,
            servers,
            // Any address of the internet will do to ask about IPv6.
            has_six: reaches([0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111].into()),
            known: Known::default(),
        }
    }

    /// The addresses of a name, IPv4 first. Empty when there is no such name.
    pub async fn look_up(&self, name: &str) -> Result<Vec<IpAddr>, Silence> {
        if let Some(found) = self.known.get(name) {
            return Ok(found);
        }
        let Some(mut search) = Search::new(name, self.has_six) else {
            return Ok(Vec::new());
        };
        let asked = search.ask_servers(&self.stack, &self.servers, ANSWERS);
        if asked.await {
            Ok(self.known.put(name, search))
        } else {
            Err(Silence)
        }
    }
}

impl Network for Arc<Stack> {
    fn write<'a>(
        &'a self,
        server: SocketAddr,
        id: u16,
        question: &'a [u8],
    ) -> BoxFuture<'a, io::Result<Message>> {
        Box::pin(async move {
            let letters = self.datagrams()?;
            letters.send(server, question);
            let mut buffer = vec![0; LARGEST];
            loop {
                let (length, from) = letters.receive(&mut buffer).await;
                if from == server
                    && let Some(message) = read(id, &buffer[..length])
                {
                    return Ok(message);
                }
            }
        })
    }

    fn call(&self, server: SocketAddr) -> BoxFuture<'_, io::Result<Stream>> {
        Box::pin(async move { Ok(Box::new(self.connect(server).await?) as Stream) })
    }
}
