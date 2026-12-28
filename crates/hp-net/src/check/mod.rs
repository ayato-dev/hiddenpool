//! Checks a route by the same way the connections of profiles go (03 §8).

pub(crate) mod http;
mod place;
pub(crate) mod stun;

use std::net::{IpAddr, Ipv6Addr};
use std::pin::pin;
use std::sync::Mutex;
use std::time::Duration;

use futures::StreamExt as _;
use futures::future::join_all;
use futures::stream::FuturesUnordered;
use hp_domain::host::Host;
use hp_domain::route::{Bare, CheckReport, DatagramCheck, Exit, HopProblem, NetProblem, Told};
use tokio::time::{Instant, timeout, timeout_at};

use crate::dial::in_turn;
use crate::{Route, Target};

/// Longer than a proxy may take, so that a silent one is told from a silent service.
const V4_ANSWERS: Duration = Duration::from_secs(10);
const V6_ANSWERS: Duration = Duration::from_secs(5);
const PLACE_ANSWERS: Duration = Duration::from_secs(4);
const PING_ANSWERS: Duration = Duration::from_secs(10);
/// How long a service has at a glance before the next one is asked as well. In some countries most
/// of them are silent.
const HEAD_START: Duration = Duration::from_secs(2);
/// The answer of a service: an address and perhaps a line break.
const ADDRESS_LENGTH: usize = 64;
const PLACE_LENGTH: usize = 4096;

/// A page to ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub secure: bool,
    pub target: Target,
    pub path: String,
}

/// Whom to ask about a way.
#[derive(Debug, Clone)]
pub struct Services {
    /// About a way that shows this computer. None of the others may see its address: it would know
    /// who is behind a profile.
    pub own: Probes,
    /// About every other way.
    pub hidden: Probes,
}

impl Services {
    pub fn of(&self, route: &Route) -> &Probes {
        if route.shows_computer() {
            &self.own
        } else {
            &self.hidden
        }
    }
}

/// The services a check asks. They know nothing of each other.
#[derive(Debug, Clone)]
pub struct Probes {
    /// Each answers with the IPv4 address it sees.
    pub v4: Vec<Page>,
    /// Asked when too few of the others have answered.
    pub v4_spare: Page,
    /// Reachable only by IPv6.
    pub v6: Vec<Page>,
    /// Answers with nothing, as fast as it can.
    pub ping: Page,
    pub stun: Vec<Target>,
    /// Each tells where the address is that it sees. The first one is believed most.
    pub places: Vec<Page>,
}

fn target(host: &str, port: u16) -> Target {
    Target {
        host: Host::Name(host.to_owned()),
        port,
    }
}

fn page(host: &str, path: &str) -> Page {
    Page {
        secure: true,
        target: target(host, 443),
        path: path.to_owned(),
    }
}

/// A page that answers with nothing.
fn ping(host: &str) -> Page {
    Page {
        secure: false,
        target: target(host, 80),
        path: "/generate_204".to_owned(),
    }
}

impl Default for Services {
    fn default() -> Self {
        Self {
            own: Probes {
                v4: vec![
                    page("ipinfo.io", "/ip"),
                    page("ipv4.wtfismyip.com", "/text"),
                    page("ifconfig.me", "/ip"),
                ],
                v4_spare: page("ipv4.seeip.org", "/"),
                v6: vec![
                    page("v6.ipinfo.io", "/ip"),
                    page("ipv6.wtfismyip.com", "/text"),
                ],
                ping: ping("connectivitycheck.gstatic.com"),
                stun: vec![
                    target("stun.l.google.com", 19302),
                    target("stun.nextcloud.com", 3478),
                ],
                places: vec![page("ipinfo.io", "/json")],
            },
            hidden: Probes {
                v4: vec![
                    page("api.ipify.org", "/"),
                    page("checkip.amazonaws.com", "/"),
                    page("ipv4.icanhazip.com", "/"),
                ],
                v4_spare: page("v4.ident.me", "/"),
                v6: vec![page("api6.ipify.org", "/"), page("ipv6.icanhazip.com", "/")],
                ping: ping("cp.cloudflare.com"),
                stun: vec![
                    target("stun.cloudflare.com", 3478),
                    target("global.stun.twilio.com", 3478),
                ],
                places: vec![
                    page("get.geojs.io", "/v1/ip/geo.json"),
                    page("ipwho.is", "/"),
                ],
            },
        }
    }
}

/// How thorough a check is.
#[derive(Debug, Clone, Copy)]
pub struct Depth {
    pub limit: Duration,
    pub pings: usize,
    /// Whether to ask where datagrams come out.
    pub datagrams: bool,
}

impl Depth {
    /// While a person waits for a browser.
    pub const LAUNCH: Self = Self {
        limit: Duration::from_secs(15),
        pings: 1,
        datagrams: true,
    };
    /// While a person waits for the check itself.
    pub const FULL: Self = Self {
        limit: Duration::from_secs(30),
        pings: 3,
        datagrams: true,
    };
}

/// Everything about the route but the place: only the application has the base.
pub async fn check(route: &Route, probes: &Probes, depth: Depth, now_ms: i64) -> CheckReport {
    let trouble = Mutex::new(None);
    let asker = Asker {
        route,
        trouble: &trouble,
    };
    let end = Instant::now() + depth.limit;
    let stun = if depth.datagrams {
        &probes.stun[..]
    } else {
        &[]
    };
    let (exit, (ipv6, latency_ms, mapped, told)) = {
        let mut rest = pin!(async {
            tokio::join!(
                by(end, ipv6(route, &probes.v6), None),
                by(end, asker.latency(&probes.ping, depth.pings), None),
                by(end, mapped(route, stun), DatagramCheck::No),
                by(end, asker.places(&probes.places), Vec::new()),
            )
        });
        let mut found = None;
        let mut exit = pin!(by(end, asker.exit(probes), Exit::Unknown { answers: 0 }));
        let exit = loop {
            tokio::select! {
                exit = &mut exit => break exit,
                all = &mut rest, if found.is_none() => found = Some(all),
            }
        };
        let rest = match (&exit, found) {
            // Nothing else matters on a way that leads nowhere, and somebody waits.
            (Exit::Unknown { .. }, _) => (None, None, DatagramCheck::No, Vec::new()),
            (_, Some(found)) => found,
            (_, None) => rest.await,
        };
        (exit, rest)
    };
    let datagrams = compared(mapped, &exit, ipv6);
    let trouble = trouble.into_inner().unwrap_or_default();
    CheckReport {
        checked_at: now_ms,
        // A site that does not answer is no news about a way that works.
        problem: trouble
            .filter(|_| matches!(exit, Exit::Unknown { .. }))
            .map(|trouble| route.told(trouble)),
        exit,
        ipv6,
        ipv6_country: None,
        latency_ms,
        datagrams,
        bare: Bare::No,
        told,
        place: None,
    }
}

/// What a part of the check has found out by the `end`. One that takes longer does not take the
/// others with it.
async fn by<T>(end: Instant, part: impl Future<Output = T>, nothing: T) -> T {
    timeout_at(end, part).await.unwrap_or(nothing)
}

/// Only the address, from the first service that answers. `datagrams`: and whether they come out
/// there too.
pub async fn glance(route: &Route, probes: &Probes, datagrams: bool, now_ms: i64) -> CheckReport {
    let trouble = Mutex::new(None);
    let asker = Asker {
        route,
        trouble: &trouble,
    };
    let exit = {
        let ask = |page| asker.address(page, V4_ANSWERS);
        let mut answers = pin!(in_turn(probes.v4.iter().map(ask), HEAD_START));
        loop {
            match answers.next().await {
                Some(Some(ip)) => break Exit::Known { ip: IpAddr::V4(ip) },
                Some(None) if !asker.blames_the_proxy() => {}
                // The others would hear the same from the proxy.
                Some(None) | None => break Exit::Unknown { answers: 0 },
            }
        }
    };
    let datagrams = match exit {
        Exit::Known { .. } if datagrams => follow(route, probes, &exit).await,
        _ => DatagramCheck::No,
    };
    let trouble = trouble.into_inner().unwrap_or_default();
    CheckReport {
        checked_at: now_ms,
        problem: trouble
            .filter(|_| matches!(exit, Exit::Unknown { .. }))
            .map(|trouble| route.told(trouble)),
        exit,
        ipv6: None,
        ipv6_country: None,
        latency_ms: None,
        datagrams,
        bare: Bare::No,
        told: Vec::new(),
        place: None,
    }
}

/// Whether datagrams come out at the `exit` of the way as well.
pub(crate) async fn follow(route: &Route, probes: &Probes, exit: &Exit) -> DatagramCheck {
    let mapped = mapped(route, &probes.stun).await;
    let ipv6 = match mapped {
        DatagramCheck::OtherAddress { ip } if ip.is_ipv6() => ipv6(route, &probes.v6).await,
        _ => None,
    };
    compared(mapped, exit, ipv6)
}

/// Datagrams from an address connections come from as well are as they should be.
fn compared(mapped: DatagramCheck, exit: &Exit, ipv6: Option<Ipv6Addr>) -> DatagramCheck {
    match (mapped, exit) {
        (DatagramCheck::OtherAddress { ip }, Exit::Known { ip: seen })
            if ip == *seen || ipv6.is_some_and(|six| ip == six) =>
        {
            DatagramCheck::Yes
        }
        (mapped, _) => mapped,
    }
}

struct Asker<'a> {
    route: &'a Route,
    /// The first thing that went wrong on the way.
    trouble: &'a Mutex<Option<HopProblem>>,
}

impl Asker<'_> {
    async fn ask(&self, page: &Page, limit: usize, patience: Duration) -> Option<Vec<u8>> {
        match timeout(patience, http::get(self.route, page, limit)).await {
            Ok(Ok(answer)) => Some(answer.body),
            Ok(Err(problem)) => {
                self.note(problem);
                None
            }
            Err(_) => {
                let problem = NetProblem::SiteSilent;
                self.note(HopProblem { hop: 0, problem });
                None
            }
        }
    }

    fn note(&self, problem: HopProblem) {
        if let Ok(mut trouble) = self.trouble.lock() {
            // What a proxy does wrong matters more than a silent site.
            if trouble.is_none_or(|kept: HopProblem| !kept.problem.is_about_the_proxy()) {
                *trouble = Some(problem);
            }
        }
    }

    fn blames_the_proxy(&self) -> bool {
        let trouble = self.trouble.lock();
        trouble.is_ok_and(|it| it.is_some_and(|it| it.problem.is_about_the_proxy()))
    }

    async fn address<A: std::str::FromStr>(&self, page: &Page, patience: Duration) -> Option<A> {
        let body = self.ask(page, ADDRESS_LENGTH, patience).await?;
        http::read_address(&body)
    }

    async fn exit(&self, probes: &Probes) -> Exit {
        let ask = |page| self.address::<std::net::Ipv4Addr>(page, V4_ANSWERS);
        let mut answers: FuturesUnordered<_> = probes.v4.iter().map(ask).collect();
        let mut seen: Vec<IpAddr> = Vec::new();
        while let Some(answer) = answers.next().await {
            let Some(ip) = answer.map(IpAddr::V4) else {
                continue;
            };
            // Two are enough. The third may be slow or closed in this country.
            if seen.contains(&ip) {
                return Exit::Known { ip };
            }
            seen.push(ip);
        }
        if seen.len() < 2
            && let Some(ip) = ask(&probes.v4_spare).await.map(IpAddr::V4)
        {
            if seen.contains(&ip) {
                return Exit::Known { ip };
            }
            seen.push(ip);
        }
        match seen.len() {
            0 | 1 => Exit::Unknown {
                answers: u8::from(!seen.is_empty()),
            },
            _ => Exit::Changing { ips: seen },
        }
    }

    async fn places(&self, pages: &[Page]) -> Vec<Told> {
        // The way works without them.
        let quiet = Mutex::new(None);
        let asker = Asker {
            route: self.route,
            trouble: &quiet,
        };
        let ask = async |page| {
            let answer = asker.ask(page, PLACE_LENGTH, PLACE_ANSWERS).await?;
            place::read(&answer)
        };
        let told = join_all(pages.iter().map(ask)).await;
        told.into_iter().flatten().collect()
    }

    async fn latency(&self, page: &Page, times: usize) -> Option<u32> {
        let mut samples = Vec::new();
        for _ in 0..times {
            let started = Instant::now();
            let asked = timeout(PING_ANSWERS, http::get(self.route, page, ADDRESS_LENGTH)).await;
            let Ok(Ok(answer)) = asked else { break };
            let took = answer.first_byte.duration_since(started);
            samples.push(u32::try_from(took.as_millis()).unwrap_or(u32::MAX));
        }
        samples.sort_unstable();
        samples.get(samples.len() / 2).copied()
    }
}

async fn ipv6(route: &Route, pages: &[Page]) -> Option<Ipv6Addr> {
    // Tor would look for another way out, and stay on it.
    if route.is_tor() {
        return None;
    }
    // A silent IPv6 is no trouble: most proxies have none.
    let quiet = Mutex::new(None);
    let asker = Asker {
        route,
        trouble: &quiet,
    };
    let ask = |page| asker.address::<Ipv6Addr>(page, V6_ANSWERS);
    let answers = join_all(pages.iter().map(ask)).await;
    answers.into_iter().flatten().next()
}

/// The address the first server to answer has seen, or that none did.
async fn mapped(route: &Route, servers: &[Target]) -> DatagramCheck {
    if !route.carries_datagrams() {
        return DatagramCheck::NotSupported;
    }
    if servers.is_empty() {
        return DatagramCheck::No;
    }
    let asked = servers
        .iter()
        .map(|server| Box::pin(stun::ask(route, server)));
    match futures::future::select_ok(asked).await {
        Ok((ip, _)) => DatagramCheck::OtherAddress { ip },
        Err(_) => DatagramCheck::No,
    }
}
