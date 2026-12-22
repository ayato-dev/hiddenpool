//! Datagrams of a browser between its entrance and the way out.

use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::{Instant, sleep, sleep_until};

use super::meter::Meter;
use crate::route::{Datagrams, unpack};
use crate::{address, policy};

const IDLE: Duration = Duration::from_secs(300);
const LARGEST: usize = 64 * 1024;
const AFTER_ERROR: Duration = Duration::from_millis(10);

/// Works until the browser closes `control`, the way out is gone or nothing happens for long.
pub async fn serve(
    mut control: TcpStream,
    relay: &UdpSocket,
    port: u16,
    mut way: Datagrams,
    meter: &Meter,
) {
    // Only one program may use the association: the one that asked for it.
    let mut browser = (port != 0).then(|| SocketAddr::from(([127, 0, 0, 1], port)));
    let (mut outgoing, mut incoming) = (vec![0; LARGEST], vec![0; LARGEST]);
    let mut packet = Vec::new();
    let mut idle_since = Instant::now();
    loop {
        tokio::select! {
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
                if !policy::allows(&target.host) {
                    continue;
                }
                idle_since = Instant::now();
                meter.up(length - start);
                way.send(&target, &outgoing[start..length]).await;
            }
            received = way.receive(&mut incoming) => {
                let Ok((from, data)) = received else { return };
                let Some(browser) = browser else { continue };
                idle_since = Instant::now();
                meter.down(data.len());
                packet.clear();
                packet.extend([0, 0, 0]);
                address::put(&mut packet, &from);
                packet.extend(data);
                if relay.send_to(&packet, browser).await.is_err() {
                    sleep(AFTER_ERROR).await;
                }
            }
        }
    }
}
