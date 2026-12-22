//! Schema of the `hp.worker` channel between the application and a network process (01 §7).
//!
//! Secrets go one way only: inside [`WorkerInit`], through the standard input of the new
//! process. Nothing that goes through the pipe can carry a [`Secret`].

use std::path::PathBuf;

use hp_domain::proxy::{Hop, HopProblem, Proxy};
use hp_domain::{RouteId, Secret};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

pub const PROTO: &str = "hp.worker";
pub const MAJOR: u32 = 1;
pub const MINOR: u32 = 0;

pub const LISTENER_OPEN: &str = "listener.open";
pub const LISTENER_ATTACH_HOLDER: &str = "listener.attach_holder";
pub const LISTENER_CLOSE: &str = "listener.close";
pub const STATE_DUMP: &str = "state.dump";
pub const HEALTH: &str = "health";
pub const SHUTDOWN: &str = "shutdown";
/// A notice of the worker, at most once a second: the entrances that have changed.
pub const STATS_TICK: &str = "stats.tick";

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
    /// The folder of the logs of the application.
    pub logs: PathBuf,
    /// The proxies in their order. Empty for the straight way.
    #[serde(serialize_with = "expose", deserialize_with = "hide")]
    pub hops: Vec<Hop>,
}

impl WorkerInit {
    /// The bytes for the standard input of the worker.
    pub fn expose_for_bootstrap(&self) -> serde_json::Result<Secret<Vec<u8>>> {
        serde_json::to_vec(self).map(Secret::new)
    }
}

/// The only place where the password of a proxy is written out.
#[derive(Serialize)]
struct Exposed<'a> {
    proxy: &'a Proxy,
    password: &'a str,
}

#[derive(Deserialize)]
struct Hidden {
    proxy: Proxy,
    password: String,
}

fn expose<S: Serializer>(hops: &[Hop], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(hops.iter().map(|hop| Exposed {
        proxy: &hop.proxy,
        password: hop.password.expose(),
    }))
}

fn hide<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Hop>, D::Error> {
    let hops = Vec::<Hidden>::deserialize(deserializer)?.into_iter();
    let hide = |hop: Hidden| Hop {
        proxy: hop.proxy,
        password: Secret::new(hop.password),
    };
    Ok(hops.map(hide).collect())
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
    pub active_conns: u32,
    pub udp_assocs: u32,
    pub rejected: u64,
    /// What is wrong with a proxy now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<HopProblem>,
}
