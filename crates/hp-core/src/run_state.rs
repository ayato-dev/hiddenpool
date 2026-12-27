//! What is remembered on the disk about the programs that outlive us (01 §8.1). After a crash
//! of HiddenPool the browsers and their network go on, and the next start finds them by this
//! file.

use std::io::ErrorKind;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use hp_domain::{ProfileId, RouteId};
use hp_platform::files::replace_unflushed;
use hp_platform::process::{Identity, Process};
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
    /// What sites have seen of its way at the start.
    #[serde(default)]
    pub seen: Seen,
    /// It goes this way only until it closes.
    #[serde(default)]
    pub is_other_way: bool,
}

/// The port the browser goes to. It must lead to the same route for as long as the browser
/// lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntranceRecord {
    pub route_id: RouteId,
    pub listener_id: Uuid,
    pub port: u16,
    pub datagrams: bool,
    /// Where the way came out when the profile opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<IpAddr>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerRecord {
    pub route_id: RouteId,
    pub process: Identity,
    pub pipe_name: String,
    /// Proves to the worker that we are the ones who started it.
    pub session_key: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct RunState {
    format: u32,
    pub sessions: Vec<SessionRecord>,
    pub workers: Vec<WorkerRecord>,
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
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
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
        Ok(state) if state.format == FORMAT => state,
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
