//! Datagrams of a browser between its entrance and the way out.

use std::net::SocketAddr;
use std::pin::pin;
use std::time::Duration;

use futures::stream::FuturesUnordered;
use futures::{FutureExt as _, StreamExt as _};
use tokio::io::AsyncReadExt;
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::{Instant, sleep, sleep_until};

use super::Gate;
use super::nameless::Nameless;
use crate::route::{Datagrams, unpack};
use crate::{address, policy};

const IDLE: Duration = Duration::from_secs(300);
/// More datagrams than this do not wait for the addresses behind their names.
const SEARCHES: usize = 64;
const LARGEST: usize = 64 * 1024;
const AFTER_ERROR: Duration = Duration::from_millis(10);

/// Works until the browser closes `control`, the way out is gone or nothing happens for long.
/// While the `gate` is held nothing goes out: a datagram that is lost is sent again by whoever
/// needs it.
pub async fn serve(
    mut control: TcpStream,
    relay: &UdpSocket,
    port: u16,
    mut way: Datagrams,
    gate: &Gate,
) {
    // Only one program may use the association: the one that asked for it.
    let mut browser = (port != 0).then(|| SocketAddr::from(([127, 0, 0, 1], port)));
    let (mut outgoing, mut incoming) = (vec![0; LARGEST], vec![0; LARGEST]);
    let mut packet = Vec::new();
    let mut nameless = Nameless::default();
    // A name that takes long holds up only what is meant for it.
    let mut searches = FuturesUnordered::new();
    let mut idle_since = Instant::now();
    let mut end = pin!(gate.has_no_datagrams());
    let mut is_over = false;
    loop {
        tokio::select! {
            () = &mut end, if !is_over => (way, is_over) = (Datagrams::Nowhere, true),
            _ = control.read_u8() => return,
            () = sleep_until(idle_since + IDLE) => return,
            received = relay.recv_from(&mut outgoing) => {
                let Ok((length, from)) = received else {
                    sleep(AFTER_ERROR).await;
                    continue;
                };
                if *browser.get_or_insert(from) != from {
                    continue;
                }
                let Some((target, start)) = unpack(&outgoing[..length]) else { continue };
                if gate.is_held() {
                    continue;
                }
                let data = &outgoing[start..length];
                let targets = if Nameless::is(&target) && nameless.remembers(data, target.port) {
                    &gate.stun[..]
                } else if policy::allows(&target.host) {
                    std::slice::from_ref(&target)
                } else {
                    continue;
                };
                idle_since = Instant::now();
                gate.meter.up(data.len());
                for target in targets {
                    let found = way.find(target);
                    let mut found = Box::pin(async move {
                        let target = found.await?;
                        let judged = gate.judge.lets(&gate.route, &target.host);
                        judged.await.is_ok().then_some(target)
                    });
                    match (&mut found).now_or_never() {
                        Some(Some(target)) => way.send(&target, data).await,
                        None if searches.len() < SEARCHES => {
                            let data = data.to_vec();
                            searches.push(async move { (found.await, data) });
                        }
                        Some(None) | None => {}
                    }
                }
            }
            Some((found, data)) = searches.next() => {
                if let Some(target) = found && !gate.is_held() {
                    way.send(&target, &data).await;
                }
            }
            received = way.receive(&mut incoming) => {
                let Ok((from, data)) = received else { return };
                let Some(browser) = browser else { continue };
                idle_since = Instant::now();
                gate.meter.down(data.len());
                packet.clear();
                packet.extend([0, 0, 0]);
                address::put(&mut packet, &nameless.answers(data).unwrap_or(from));
                packet.extend(data);
                if relay.send_to(&packet, browser).await.is_err() {
                    sleep(AFTER_ERROR).await;
                }
            }
        }
    }
}
