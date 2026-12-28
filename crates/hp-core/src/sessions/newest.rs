//! Profiles of an older browser on their way to the newest one (02 §5.10): not before it is here,
//! and not while they are open or locked.

use std::collections::HashSet;

use hp_domain::ProfileId;
use hp_domain::command::profiles::BrowsersUpdated;
use hp_domain::profile::ProfileCard;
use hp_domain::session::SessionState;

use super::SessionsService;
use crate::error::CoreError;

impl SessionsService {
    /// `ids`: nobody means everybody, in the bin too.
    pub async fn update_browsers(&self, ids: &[ProfileId]) -> Result<BrowsersUpdated, CoreError> {
        let parts = &self.inner.parts;
        let cards = if ids.is_empty() {
            self.everybody().await?
        } else {
            self.cards(ids).await?
        };
        let older = parts.engines.older(&cards);
        for older in &older {
            parts.engines.is_newer_here(older).await?;
        }
        let ids = older.into_iter().flat_map(|older| older.profile_ids);
        let ids: Vec<ProfileId> = ids.collect();
        parts.state.change(|state| state.outdated.extend(&ids));
        self.give_newest(None).await?;
        let waiting = ids.iter().filter(|id| self.is_outdated(**id)).count();
        Ok(BrowsersUpdated {
            updated: ids.len() - waiting,
            waiting,
            locked: cards.iter().filter(|card| card.is_locked()).count(),
        })
    }

    /// In the bin too.
    pub(super) async fn everybody(&self) -> Result<Vec<ProfileCard>, CoreError> {
        let rows = self.inner.parts.store.profiles();
        let mut cards = rows.list(false).await?;
        cards.extend(rows.list(true).await?);
        Ok(cards)
    }

    pub(super) fn is_outdated(&self, id: ProfileId) -> bool {
        self.inner.parts.state.state().outdated.contains(&id)
    }

    /// Gives the newest browser to those that wait for it. `closing`: the session of this one is
    /// at its end.
    async fn give_newest(&self, closing: Option<ProfileId>) -> Result<(), CoreError> {
        let parts = &self.inner.parts;
        let wanted = parts.state.state().outdated.clone();
        if wanted.is_empty() {
            return Ok(());
        }
        let mut cards = self.everybody().await?;
        cards.retain(|card| wanted.contains(&card.id));
        // Which browser a locked one has is seen only when its password is given.
        let locked = cards.iter().filter(|card| card.is_locked());
        let mut waiting: HashSet<ProfileId> = locked.map(|card| card.id).collect();
        let (mut held, mut given) = (Vec::new(), Ok(()));
        for mut older in parts.engines.older(&cards) {
            if !matches!(parts.engines.is_newer_here(&older).await, Ok(true)) {
                waiting.extend(older.profile_ids);
                continue;
            }
            let closed = self.hold(&older.profile_ids, &SessionState::Queued);
            let is_free = |id: &ProfileId| closed.has(*id) || closing == Some(*id);
            let (free, open) = older.profile_ids.into_iter().partition(is_free);
            older.profile_ids = free;
            waiting.extend::<Vec<ProfileId>>(open);
            held.push(closed);
            given = given.and(parts.engines.renew(older).await);
        }
        // Whatever has come of it, nobody else waits. Those that are held would begin this anew.
        parts.state.change(|state| {
            let outdated = &mut state.outdated;
            outdated.retain(|id| waiting.contains(id) || !wanted.contains(id));
        });
        drop(held);
        self.forget_browser_troubles().await;
        self.tell_of_profiles();
        given
    }

    /// The same when nobody waits for an answer.
    pub(super) async fn give_newest_at_last(&self, closing: Option<ProfileId>) {
        if let Err(error) = self.give_newest(closing).await {
            tracing::error!(%error, "profiles stay with an older browser");
        }
    }
}
