//! What is remembered on the disk about the programs that outlive us (01 §8.1). After a crash
//! of HiddenPool the browsers and their network go on, and the next start finds them by this
//! file.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use hp_domain::route::Proxy;
use hp_domain::{ProfileId, RouteId};
use hp_platform::files::replace_unflushed;
use hp_platform::process::{Identity, Process};
use hp_platform::sync::lock;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::sessions::Seen;

const FORMAT: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub profile_id: ProfileId,
    pub process: Identity,
    pub since: i64,
    pub entrance: EntranceRecord,
    /// A process of ours keeps its files in memory, and without that they are gone. What the browser
    /// puts in their place on the disk is not them.
    #[serde(default)]
    pub in_memory: bool,
    /// What sites have seen of its way at the start.
    #[serde(default)]
    pub seen: Seen,
}

/// The port the browser goes to. It must lead to the same route for as long as the browser
/// lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntranceRecord {
    pub route_id: RouteId,
    pub listener_id: Uuid,
    /// The way it belongs to: see [`WorkerRecord::way_id`].
    #[serde(default)]
    pub way_id: Uuid,
    pub port: u16,
    pub datagrams: bool,
    /// Whether pages may go to sites by IPv6, where that is for us to say.
    #[serde(default = "as_ever")]
    pub ipv6: bool,
    /// Where the way came out when the profile opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<IpAddr>,
}

/// Versions up to 0.2.2 have let every way have it.
fn as_ever() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerRecord {
    pub route_id: RouteId,
    pub process: Identity,
    pub pipe_name: String,
    /// Proves to the worker that we are the ones who started it.
    pub session_key: String,
    /// The way it carries out. The next process of the same way has the same.
    #[serde(default)]
    pub way_id: Uuid,
    /// The route has been changed since, and new profiles go another way.
    #[serde(default)]
    pub is_old: bool,
    /// For the straight way: the proxy of the system it goes through.
    #[serde(default)]
    pub system_proxy: Option<Proxy>,
}

impl WorkerRecord {
    /// Whether a new profile on the route may go this way.
    pub fn suits(&self, route_id: RouteId, system_proxy: Option<&Proxy>) -> bool {
        let is_same_computer =
            route_id != RouteId::DIRECT || self.system_proxy.as_ref() == system_proxy;
        self.route_id == route_id && !self.is_old && is_same_computer
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct RunState {
    format: u32,
    pub sessions: Vec<SessionRecord>,
    pub workers: Vec<WorkerRecord>,
    /// Profiles that get the newest browser as soon as they are closed and it is here.
    #[serde(default)]
    pub outdated: HashSet<ProfileId>,
}

impl RunState {
    /// Versions up to 0.2.2 have not written down which process an entrance belongs to: it was the
    /// only one of its route.
    fn name_ways(mut self) -> Self {
        for worker in &mut self.workers {
            if worker.way_id.is_nil() {
                worker.way_id = Uuid::new_v4();
            }
        }
        for session in &mut self.sessions {
            let entrance = &mut session.entrance;
            let mut workers = self.workers.iter();
            if entrance.way_id.is_nil()
                && let Some(own) = workers.find(|worker| worker.route_id == entrance.route_id)
            {
                entrance.way_id = own.way_id;
            }
        }
        self
    }
}

#[derive(Debug)]
pub struct StateFile {
    path: PathBuf,
    state: Mutex<RunState>,
}

impl StateFile {
    /// Nothing is remembered when the file is missing or damaged.
    pub fn open(data: &Path) -> Self {
        let path = data.join("run").join("state.json");
        Self {
            state: Mutex::new(read(&path)),
            path,
        }
    }

    /// The browsers that have outlived the program. Look once: they may end at any moment.
    pub fn still_open(&self) -> Vec<(SessionRecord, Process)> {
        let records = self.state().sessions.clone().into_iter();
        let found = records.filter_map(|record| Some((record.process.find()?, record)));
        found.map(|(process, record)| (record, process)).collect()
    }

    pub fn state(&self) -> MutexGuard<'_, RunState> {
        lock(&self.state)
    }

    /// Changes the state and replaces the file at once.
    pub fn change(&self, change: impl FnOnce(&mut RunState)) {
        // Written under the lock: two writers would leave the older state.
        let mut state = self.state();
        change(&mut state);
        if let Err(e) = write(&self.path, &state) {
            tracing::error!(error = %e, "cannot remember what is running");
        }
    }
}

fn read(path: &Path) -> RunState {
    let empty = RunState {
        format: FORMAT,
        ..RunState::default()
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) => {
            if e.kind() != ErrorKind::NotFound {
                tracing::warn!(error = %e, "cannot read what was running");
            }
            return empty;
        }
    };
    match serde_json::from_slice::<RunState>(&bytes) {
        Ok(state) if state.format == FORMAT => state.name_ways(),
        _ => {
            tracing::warn!("the file with what was running is damaged");
            empty
        }
    }
}

fn write(path: &Path, state: &RunState) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Nothing it tells of outlives a power failure.
    replace_unflushed(path, &serde_json::to_vec(state)?)
}
