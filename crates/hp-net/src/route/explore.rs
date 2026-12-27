//! Finds out what the proxies are that were written down without a kind (03 §8.9).
//!
//! `SOCKS5` and HTTP can be told by their first word. HTTPS and `SOCKS4` are never guessed.

use std::sync::Arc;
use std::time::Duration;

use hp_domain::route::{Hop, HopProblem, NetProblem, Protocol};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;

use super::{BadHop, Proxies, Ready, Route, beyond};
use crate::dial::Dialer;
use crate::{Stream, Target};

/// For a connection through the proxies that are known already.
const REACHED_IN: Duration = Duration::from_secs(20);
/// For the whole talk after the connection is there.
const TELLS: Duration = Duration::from_secs(5);
/// Offers to come in with and without a password.
const SOCKS5_HELLO: [u8; 4] = [5, 2, 0, 2];
/// Any place will do: the answer matters, not the connection.
const HTTP_HELLO: &[u8] = b"CONNECT api.ipify.org:443 HTTP/1.1\r\nHost: api.ipify.org:443\r\n\r\n";

/// A route whose proxies are all known now.
#[derive(Debug)]
pub struct Explored {
    pub route: Route,
    /// What has been found out: the place of the proxy, from zero, and its protocol.
    pub found: Vec<(usize, Protocol)>,
}

#[derive(Debug, thiserror::Error)]
pub enum Unexplored {
    #[error(transparent)]
    Bad(#[from] BadHop),
    #[error("proxy {}: {}", .0.hop + 1, .0.problem)]
    Problem(HopProblem),
}

impl Route {
    /// Like [`Route::through`], but asks the proxies of an unknown kind what they are.
    pub async fn explore(hops: Vec<Hop>, dialer: Arc<dyn Dialer>) -> Result<Explored, Unexplored> {
        if hops.is_empty() {
            return Err(BadHop::None.into());
        }
        let (mut known, mut found) = (Vec::new(), Vec::new());
        for (number, mut hop) in hops.into_iter().enumerate() {
            if hop.proxy.protocol == Protocol::Unknown {
                let server = Target {
                    host: hop.proxy.host.clone(),
                    port: hop.proxy.port.get(),
                };
                let kind = kind_of(&*dialer, &known, &server).await;
                let kind = kind.map_err(Unexplored::Problem)?;
                hop.proxy.protocol = kind.ok_or(Unexplored::Problem(HopProblem {
                    hop: number,
                    problem: NetProblem::UnknownKind,
                }))?;
                found.push((number, hop.proxy.protocol.clone()));
            }
            known.push(Ready::new(hop)?);
        }
        let route = Proxies::outside(known, dialer).into();
        Ok(Explored { route, found })
    }
}

/// Asks from behind the proxies that are `known` already.
async fn kind_of(
    dialer: &dyn Dialer,
    known: &[Ready],
    server: &Target,
) -> Result<Option<Protocol>, HopProblem> {
    let reach = async || {
        let reached = timeout(REACHED_IN, beyond(dialer, known, server)).await;
        reached.unwrap_or(Err(HopProblem {
            hop: known.len(),
            problem: NetProblem::ServerSilent,
        }))
    };
    if let Some([5, _]) = first_word(reach().await?, &SOCKS5_HELLO).await {
        return Ok(Some(Protocol::Socks5));
    }
    let answer = first_word(reach().await?, HTTP_HELLO).await;
    Ok((answer == Some(*b"HTTP/1.")).then_some(Protocol::Http))
}

async fn first_word<const N: usize>(mut stream: Stream, hello: &[u8]) -> Option<[u8; N]> {
    let talk = async {
        stream.write_all(hello).await.ok()?;
        stream.flush().await.ok()?;
        let mut word = [0; N];
        stream.read_exact(&mut word).await.ok()?;
        Some(word)
    };
    timeout(TELLS, talk).await.ok().flatten()
}
