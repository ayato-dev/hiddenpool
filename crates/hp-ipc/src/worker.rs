//! Schema of the `hp.worker` channel between the application and a network process (01 §7).
//!
//! Secrets go one way only: inside [`WorkerInit`], through the standard input of the new
//! process. Nothing that goes through the pipe can carry a [`Secret`].

use std::net::IpAddr;
use std::path::PathBuf;

use hp_domain::host::Host;
use hp_domain::route::tor::Tor;
use hp_domain::route::tunnel::{Tunnel, TunnelKeys};
use hp_domain::route::xray::{Server, ServerKeys};
use hp_domain::route::{FullWay, Hop, HopProblem, Password, Protocol, Proxy};
use hp_domain::{RouteId, Secret};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

pub const PROTO: &str = "hp.worker";
/// Rises with everything the kill switch relies on as well: a process of an earlier version would
/// pass over what it does not know, and nobody would notice.
pub const MAJOR: u32 = 5;
pub const MINOR: u32 = 1;
pub const LONGEST_FRAME: usize = 1 << 20;

/// Has to come before everything that needs the route.
pub const ROUTE_START: &str = "route.start";
pub const ROUTE_CHECK: &str = "route.check";
pub const SITES_VISIT: &str = "sites.visit";
pub const LISTENER_OPEN: &str = "listener.open";
pub const LISTENER_ATTACH_HOLDER: &str = "listener.attach_holder";
pub const LISTENER_CLOSE: &str = "listener.close";
pub const LISTENER_SHUT: &str = "listener.shut";
pub const STATE_DUMP: &str = "state.dump";
pub const HEALTH: &str = "health";
pub const SHUTDOWN: &str = "shutdown";
/// A notice of the worker, at most once a second: the entrances that have changed.
pub const STATS_TICK: &str = "stats.tick";

/// `route.start` has not been called or has not succeeded.
pub const NOT_READY: i32 = -32001;
/// The route cannot be started; a [`HopProblem`] in `data` tells why.
pub const ROUTE_FAILED: i32 = -32003;
/// The port asked for is taken by somebody else.
pub const PORT_UNAVAILABLE: i32 = -32002;
pub const LISTENER_NOT_FOUND: i32 = -32004;
pub const UNAUTHORIZED: i32 = -32005;

/// The largest [`WorkerInit`] a worker reads.
pub const LARGEST_INIT: u64 = 4 << 20;

/// Everything a network process is told when it starts.
#[derive(Debug, Serialize, Deserialize)]
pub struct WorkerInit {
    pub major: u32,
    pub worker_id: Uuid,
    pub route_id: RouteId,
    pub pipe_name: String,
    pub session_key: String,
    /// The folder of the logs of all network processes.
    pub logs: PathBuf,
    #[serde(serialize_with = "expose", deserialize_with = "hide")]
    pub way: FullWay,
    /// The program that speaks to the server of the way, when it needs one.
    #[serde(default)]
    pub program: Option<PathBuf>,
    /// A folder of the route for what this program has to remember.
    #[serde(default)]
    pub folder: PathBuf,
    /// Without a proxy, the provider may keep sites back, and the way goes past its filters.
    #[serde(default)]
    pub is_filtered: bool,
}

impl WorkerInit {
    /// The bytes for the standard input of the worker.
    pub fn expose_for_bootstrap(&self) -> serde_json::Result<Secret<Vec<u8>>> {
        serde_json::to_vec(self).map(Secret::new)
    }
}

/// The only place where passwords and keys are written out.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Exposed<'a> {
    Proxies(Vec<(&'a Proxy, &'a str)>),
    Tunnel(&'a Tunnel, &'a str),
    Xray(&'a Server, &'a str),
    Tor(&'a Tor, &'a str),
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Hidden {
    Proxies(Vec<(Proxy, String)>),
    Tunnel(Box<Tunnel>, Password),
    Xray(Box<Server>, Password),
    Tor(Tor, Password),
}

fn expose<S: Serializer>(way: &FullWay, serializer: S) -> Result<S::Ok, S::Error> {
    match way {
        FullWay::Proxies(hops) => {
            let hops = hops
                .iter()
                .map(|hop| (&hop.proxy, hop.password.expose().as_str()));
            Exposed::Proxies(hops.collect()).serialize(serializer)
        }
        FullWay::Tunnel(tunnel, keys) => {
            Exposed::Tunnel(tunnel, keys.write().expose()).serialize(serializer)
        }
        FullWay::Xray(server, keys) => {
            Exposed::Xray(server, keys.write().expose()).serialize(serializer)
        }
        FullWay::Tor(tor, bridges) => Exposed::Tor(tor, bridges.expose()).serialize(serializer),
    }
}

fn hide<'de, D: Deserializer<'de>>(deserializer: D) -> Result<FullWay, D::Error> {
    Ok(match Hidden::deserialize(deserializer)? {
        Hidden::Proxies(hops) => {
            let hops = hops.into_iter().map(|(proxy, password)| Hop {
                proxy,
                password: Secret::new(password),
            });
            FullWay::Proxies(hops.collect())
        }
        Hidden::Tunnel(tunnel, keys) => {
            let keys = TunnelKeys::read(keys.expose(), tunnel.peers.len());
            FullWay::Tunnel(tunnel, keys.map_err(serde::de::Error::custom)?)
        }
        Hidden::Tor(tor, bridges) => FullWay::Tor(tor, bridges),
        Hidden::Xray(server, keys) => FullWay::Xray(server, ServerKeys::read(keys.expose())),
    })
}

/// `hello`: who is there and the key that proves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub proto: String,
    pub major: u32,
    pub minor: u32,
    pub session_key: String,
}

impl Hello {
    #[must_use]
    pub fn current(session_key: &str) -> Self {
        Self {
            proto: PROTO.to_owned(),
            major: MAJOR,
            minor: MINOR,
            session_key: session_key.to_owned(),
        }
    }

    #[must_use]
    pub fn is_compatible(&self) -> bool {
        self.proto == PROTO && self.major == MAJOR
    }
}

/// `route.start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteStart {
    /// Ports that belong to profiles, even if nobody listens there now. A program that is
    /// started for the route takes another one.
    #[serde(default)]
    pub avoid_ports: Vec<u16>,
}

/// The answer to `route.start`: what the proxies without a kind turned out to be, and what a
/// page must not notice on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteStarted {
    pub found: Vec<FoundKind>,
    /// Where a program of somebody else listens for this process.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner_port: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundKind {
    /// The place of the proxy, from zero.
    pub hop: usize,
    pub kind: Protocol,
}

/// `sites.visit`: which of these sites open. The answer has a `SiteAnswer` for each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SitesVisit {
    pub sites: Vec<Host>,
}

/// `route.check`. The answer is a `CheckReport` without the place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteCheck {
    pub depth: CheckDepth,
    /// The time of the report: the worker has no clock of its own.
    pub now_ms: i64,
    /// The entrance the check is for. In Tor each has an address of its own.
    #[serde(default)]
    pub listener_id: Uuid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckDepth {
    /// Only the address, as one service sees it: often, and for as few bytes as possible.
    Glance,
    /// While a person waits for a browser.
    Launch,
    /// While a person waits for the check itself.
    Full,
}

/// `listener.open`: a new entrance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenerOpen {
    pub listener_id: Uuid,
    /// Exactly this port, or any for 0.
    pub port: u16,
    /// Ports that belong to other profiles, even if nobody listens there now.
    pub avoid_ports: Vec<u16>,
    /// Whether datagrams come back through this way.
    pub datagrams: bool,
    /// Whether pages may go to sites by IPv6, where it is this process that looks their names up.
    pub ipv6: bool,
    /// Nothing goes through until `listener.shut` says otherwise.
    pub is_shut: bool,
    /// Where the way is known to come out. One that may come out elsewhere by now lets nothing
    /// through before the entrance has seen this address itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<IpAddr>,
}

/// `listener.shut`: the entrance keeps its port, but nothing goes through any more, and what is
/// open ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenerShut {
    pub listener_id: Uuid,
    pub is_shut: bool,
    /// For an entrance that opens again: where its way comes out by now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<IpAddr>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenerOpened {
    pub port: u16,
}

/// The process an entrance belongs to. The time tells it from another one with the same id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    pub pid: u32,
    pub created: u64,
}

/// `listener.attach_holder`: the entrance closes together with this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachHolder {
    pub listener_id: Uuid,
    #[serde(flatten)]
    pub holder: Holder,
}

/// `listener.close`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenerClose {
    pub listener_id: Uuid,
}

/// The answer to `state.dump` and the notice `stats.tick`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listeners {
    pub listeners: Vec<ListenerState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenerState {
    pub listener_id: Uuid,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder: Option<Holder>,
    /// Bytes since the entrance opened.
    pub up_bytes: u64,
    pub down_bytes: u64,
    /// Nothing goes through until `listener.shut` says otherwise.
    #[serde(default)]
    pub is_shut: bool,
    /// Whether datagrams go through. Once they have been seen elsewhere, none do any more.
    pub datagrams: bool,
    /// What is wrong with a proxy now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<HopProblem>,
}
