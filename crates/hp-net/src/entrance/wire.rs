//! A tripwire for a way through another program of this computer, such as Happ or the VPN of the
//! system. One press switches it off, and then many of them let everything through past their
//! server. Whatever went through breaks off at that very moment, so one connection is kept open
//! all the time: once it breaks, new ones wait until somebody has seen where they come out.
//!
//! The straight way without a VPN needs that only once: a VPN may have broken off between the
//! check of the way and its first page.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use http_body_util::{BodyExt as _, Empty, Limited};
use hyper::StatusCode;
use hyper::body::Bytes;
use hyper::client::conn::http1::{self, SendRequest};
use hyper_util::rt::TokioIo;
use tokio::time::{Instant, sleep, timeout};
use tokio_util::task::AbortOnDropHandle;

use super::Gate;
use crate::Route;
use crate::check::{Page, http};

const ANSWERS: Duration = Duration::from_secs(8);
/// The other end hears of us so often that it does not hang up for want of something to do.
const SAYS_HELLO: Duration = Duration::from_secs(20);
/// A connection that ends sooner than this was no tripwire.
const HOLDS: Duration = Duration::from_secs(5);
/// So many of them one after another: the services hang up by themselves.
const USELESS: usize = 3;
const SOON: Duration = Duration::from_secs(1);
/// Before the next try, when the services cannot be reached or are of no use.
const LATER: Duration = Duration::from_secs(60);
/// An address and perhaps a line break.
const LONGEST: usize = 64;

/// `pages`: services that tell the address they see. `approved`: the one the way is known to come
/// out at.
pub async fn watch(gate: &Gate, pages: &[Page], approved: Option<IpAddr>) {
    let mut known: HashSet<IpAddr> = approved.into_iter().collect();
    let (mut silent, mut useless) = (0, 0);
    for page in pages.iter().cycle() {
        let Some(mut wire) = Wire::tie(&gate.route, page).await else {
            silent += 1;
            let is_urgent = gate.is_held() || silent < pages.len();
            sleep(if is_urgent { SOON } else { LATER }).await;
            continue;
        };
        silent = 0;
        let ip = IpAddr::from(wire.ip);
        // When nobody could tell at the start where the way comes out, this is the start.
        if !known.is_empty() && !known.contains(&ip) {
            // Only the application can tell whether this is the same place.
            gate.hold();
            tokio::select! {
                () = gate.is_free() => {}
                () = wire.breaks() => continue,
            }
        }
        // Only now, when somebody has seen where it leads out, may anything go on.
        known.insert(ip);
        gate.free();
        if !gate.route.is_near() {
            return;
        }
        if useless == USELESS {
            useless = 0;
            sleep(LATER).await;
            continue;
        }
        let since = Instant::now();
        wire.breaks().await;
        gate.hold();
        let was_useless = since.elapsed() < HOLDS;
        useless = if was_useless { useless + 1 } else { 0 };
    }
}

struct Wire<'a> {
    page: &'a Page,
    sender: SendRequest<Empty<Bytes>>,
    connection: AbortOnDropHandle<()>,
    ip: Ipv4Addr,
}

impl<'a> Wire<'a> {
    async fn tie(route: &Route, page: &'a Page) -> Option<Self> {
        let tied = async {
            let stream = http::open(route, page).await.ok()?;
            let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await.ok()?;
            let connection = tokio::spawn(async move {
                // How it ends does not matter, only that it does.
                let _ = connection.await;
            });
            let connection = AbortOnDropHandle::new(connection);
            let ip = ask(&mut sender, page).await?;
            Some(Self {
                page,
                sender,
                connection,
                ip,
            })
        };
        timeout(ANSWERS, tied).await.ok().flatten()
    }

    async fn breaks(&mut self) {
        loop {
            tokio::select! {
                _ = &mut self.connection => return,
                () = sleep(SAYS_HELLO) => {
                    let answer = timeout(ANSWERS, ask(&mut self.sender, self.page)).await;
                    if answer != Ok(Some(self.ip)) {
                        return;
                    }
                }
            }
        }
    }
}

async fn ask(sender: &mut SendRequest<Empty<Bytes>>, page: &Page) -> Option<Ipv4Addr> {
    let response = sender.send_request(http::request(page)?).await.ok()?;
    if response.status() != StatusCode::OK {
        return None;
    }
    let body = Limited::new(response.into_body(), LONGEST).collect().await;
    let body = body.ok()?.to_bytes();
    std::str::from_utf8(&body).ok()?.trim().parse().ok()
}
