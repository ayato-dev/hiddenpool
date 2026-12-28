//! Disposable profiles leave nothing behind: neither what their browser has kept nor the device
//! they have passed for.

use hp_domain::ProfileId;
use hp_domain::profile::{ProfileCard, ProfileKind};
use hp_domain::session::{LaunchProblem, SessionState};

use super::ready::internal;
use super::{SessionsService, Wishes};

impl SessionsService {
    /// Does nothing with a profile of the other kind.
    pub(super) async fn erase_disposable(&self, id: ProfileId) -> Result<(), LaunchProblem> {
        let parts = &self.inner.parts;
        let card = parts.store.profiles().get(id).await;
        if !card.is_ok_and(|card| card.kind == ProfileKind::Disposable) {
            return Ok(());
        }
        let folders = parts.folders.clone();
        let erased = tokio::task::spawn_blocking(move || folders.throw_away(&folders.path(id)));
        let erased = erased.await.map_err(internal(id)).and_then(|erased| {
            erased.map_err(|error| {
                tracing::warn!(profile = %id, %error, "the data of a profile are not erased yet");
                LaunchProblem::NotErased
            })
        });
        // The next start draws another device in any case. This one no site has seen.
        if let Err(error) = parts.profiles.regenerate(vec![id]).await {
            tracing::warn!(profile = %id, %error, "a profile keeps the device it has passed for");
        }
        self.tell_of_profiles();
        erased
    }

    /// The program or the computer may have gone down while such a profile was open. Call once at
    /// the start, after the browsers that are still open have been found.
    pub async fn erase_what_is_left(&self) {
        let cards = self.everybody().await.unwrap_or_else(|error| {
            tracing::error!(%error, "nobody knows what is left to erase");
            Vec::new()
        });
        self.erase_late(&cards).await;
    }

    /// What is left of disposable profiles. One with a password is seen to with the others that
    /// have one, and an open one is erased when it closes.
    pub(super) async fn erase_late(&self, cards: &[ProfileCard]) {
        let parts = &self.inner.parts;
        let is_left = |card: &&ProfileCard| {
            let is_disposable = card.kind == ProfileKind::Disposable && card.seal.is_none();
            is_disposable && parts.folders.lies_open(card.id)
        };
        let left: Vec<_> = cards.iter().filter(is_left).collect();
        let ids: Vec<ProfileId> = left.iter().map(|card| card.id).collect();
        // All of them at once: at the end of the first one others may be held for a newer browser.
        let mut held = self.hold(&ids, &SessionState::Closing { stuck: false });
        for card in left {
            // A browser nobody has found again works with its data.
            let program = parts.program(card, &Wishes::default()).await;
            if !matches!(program, Err(LaunchProblem::InUse)) {
                tracing::info!(profile = %card.id, "a disposable profile is erased late");
                self.clear_up(&mut held, card.id);
            }
        }
    }
}
