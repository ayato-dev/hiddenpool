//! Closed profiles nobody may open for a while: their data are on their way somewhere, or
//! something is found out about them first.

use std::collections::HashMap;

use hp_domain::ProfileId;
use hp_domain::session::SessionState;
use tokio_util::sync::CancellationToken;

use super::sealed::Pace;
use super::{Entries, Entry, SessionsService, Wishes, is_active};
use crate::error::CoreError;

/// Lets the profiles go when it is dropped.
pub(crate) struct Held {
    sessions: SessionsService,
    places: HashMap<ProfileId, Place>,
    pace: Pace,
}

/// Of one profile in the list of sessions.
pub(super) struct Place {
    /// The person wants the profile, or the end of the program.
    pub close: CancellationToken,
    /// What the list told before: a failed start is still a failed start.
    pub before: Option<Entry>,
}

impl SessionsService {
    /// Holds those of the profiles that are closed. Nobody is told of it yet.
    pub fn hold(&self, ids: &[ProfileId], state: &SessionState) -> Held {
        self.hold_closed(&mut self.entries(), ids, state)
    }

    /// Holds all of the profiles, or none when one of them is not closed.
    pub fn hold_all(&self, ids: &[ProfileId], state: &SessionState) -> Result<Held, CoreError> {
        let mut entries = self.entries();
        if let Some(open) = ids.iter().find(|id| is_active(&entries, **id)) {
            return Err(CoreError::ProfileRunning(*open));
        }
        Ok(self.hold_closed(&mut entries, ids, state))
    }

    fn hold_closed(&self, entries: &mut Entries, ids: &[ProfileId], state: &SessionState) -> Held {
        let mut places = HashMap::new();
        for id in ids {
            if is_active(entries, *id) {
                continue;
            }
            let wishes = Wishes::default();
            let close = wishes.close.clone();
            let before = entries.insert(*id, Entry::new(state.clone(), wishes));
            places.insert(*id, Place { close, before });
        }
        Held {
            sessions: self.clone(),
            places,
            pace: Pace::default(),
        }
    }
}

impl Held {
    pub fn has(&self, id: ProfileId) -> bool {
        self.places.contains_key(&id)
    }

    /// Somebody else looks after the profile from now on. `None`: it is not held.
    pub(super) fn pass(&mut self, id: ProfileId) -> Option<Place> {
        self.places.remove(&id)
    }

    /// The profiles go to the bin: nobody asks any more what was wrong with them.
    pub fn forget(mut self) {
        let mut checks = self.sessions.checks();
        for (id, place) in &mut self.places {
            place.before = None;
            checks.remove(id);
        }
    }

    /// Shows how far their way into a file is. `false`: the person wants one of them, or the end
    /// of the program.
    pub fn tell(&self, done: u64, whole: u64) -> bool {
        if !self.pace.is_time() {
            return true;
        }
        {
            let mut entries = self.sessions.entries();
            for id in self.places.keys() {
                if let Some(entry) = entries.get_mut(id) {
                    entry.state = SessionState::Moving { done, whole };
                }
            }
        }
        self.sessions.tell();
        let mut places = self.places.values();
        !places.any(|place| place.close.is_cancelled())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.places.is_empty() {
            return;
        }
        let mut ids = self.places.keys();
        let is_outdated = ids.any(|id| self.sessions.is_outdated(*id));
        let mut locked = Vec::new();
        {
            let mut entries = self.sessions.entries();
            for (id, place) in self.places.drain() {
                match place.before {
                    Some(before) => entries.insert(id, before),
                    None => entries.remove(&id),
                };
                if self.sessions.seals().is_leaving(id) {
                    locked.push(id);
                }
            }
        }
        self.sessions.tell();
        if !locked.is_empty() {
            self.sessions.lock_at_last(locked);
        }
        if is_outdated {
            let sessions = self.sessions.clone();
            tokio::spawn(async move { sessions.give_newest_at_last(None).await });
        }
    }
}
