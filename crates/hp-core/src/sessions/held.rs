//! Closed profiles nobody may open for a while: their data are on their way into a file.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use hp_domain::ProfileId;
use hp_domain::session::SessionState;
use tokio_util::sync::CancellationToken;

use super::sealed::TELLS_EVERY;
use super::{Entry, SessionsService, Wishes};

/// Lets the profiles go when it is dropped.
pub(crate) struct Held {
    sessions: SessionsService,
    /// What the list of sessions told of them before: a failed start is still a failed start.
    before: HashMap<ProfileId, Option<Entry>>,
    stops: CancellationToken,
    told: Mutex<Option<Instant>>,
}

impl SessionsService {
    /// Holds those of the profiles that are closed.
    pub fn hold(&self, ids: &[ProfileId]) -> Held {
        let wishes = Wishes::default();
        let state = SessionState::Moving { done: 0, whole: 0 };
        let mut before = HashMap::new();
        {
            let mut entries = self.entries();
            for id in ids {
                if entries.get(id).is_some_and(|entry| entry.state.is_active()) {
                    continue;
                }
                let old = entries.insert(*id, Entry::new(state.clone(), wishes.clone()));
                before.insert(*id, old);
            }
        }
        self.tell();
        Held {
            sessions: self.clone(),
            before,
            stops: wishes.close,
            told: Mutex::default(),
        }
    }
}

impl Held {
    pub fn has(&self, id: ProfileId) -> bool {
        self.before.contains_key(&id)
    }

    /// The person wants one of them, or the end of the program.
    pub fn stops(&self) -> CancellationToken {
        self.stops.clone()
    }

    pub fn tell(&self, done: u64, whole: u64) {
        {
            let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
            if told.is_some_and(|told| told.elapsed() < TELLS_EVERY) {
                return;
            }
            *told = Some(Instant::now());
        }
        {
            let mut entries = self.sessions.entries();
            for id in self.before.keys() {
                if let Some(entry) = entries.get_mut(id) {
                    entry.state = SessionState::Moving { done, whole };
                }
            }
        }
        self.sessions.tell();
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        {
            let mut entries = self.sessions.entries();
            for (id, before) in self.before.drain() {
                match before {
                    Some(before) => entries.insert(id, before),
                    None => entries.remove(&id),
                };
            }
        }
        self.sessions.tell();
    }
}
