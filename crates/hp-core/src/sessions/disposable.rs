//! Disposable profiles leave nothing behind: neither what their browser has kept nor the device
//! they have passed for.

use hp_domain::ProfileId;
use hp_domain::profile::{ProfileCard, ProfileKind};
use hp_domain::session::{LaunchProblem, SessionState};

use super::{SessionsService, Wishes};

impl SessionsService {
    /// Does nothing with a profile of the other kind.
    pub(super) async fn erase_disposable(&self, id: ProfileId) {
        let parts = &self.inner.parts;
        let card = parts.store.profiles().get(id).await;
        if !card.is_ok_and(|card| card.kind == ProfileKind::Disposable) {
            return;
        }
        let folders = parts.folders.clone();
        let erased = tokio::task::spawn_blocking(move || folders.throw_away(&folders.path(id)));
        // Whatever something holds for longer goes a little later, or at the next start.
        if let Ok(Err(error)) = erased.await {
            tracing::warn!(profile = %id, %error, "the data of a profile are not erased yet");
        }
        // The next start draws another device in any case. This one no site has seen.
        if let Err(error) = parts.profiles.regenerate(vec![id]).await {
            tracing::warn!(profile = %id, %error, "a profile keeps the device it has passed for");
        }
        self.tell_of_profiles();
    }

    /// The program or the computer may have gone down while such a profile was open. One with a
    /// password is seen to with the others that have one. Call once at the start, after the
    /// browsers that are still open have been found.
    pub fn erase_what_is_left(&self) {
        let this = self.clone();
        tokio::spawn(async move {
            for card in this.left_disposable().await {
                // Nobody opens it meanwhile, and an open one is erased when it closes.
                let held = this.hold(&[card.id], &SessionState::Closing { stuck: false });
                if !held.has(card.id) {
                    continue;
                }
                let program = this.inner.parts.program(&card, &Wishes::default()).await;
                // A browser nobody has found again works with its data.
                if !matches!(program, Err(LaunchProblem::InUse)) {
                    tracing::info!(profile = %card.id, "a disposable profile is erased late");
                    this.erase_disposable(card.id).await;
                }
            }
        });
    }

    async fn left_disposable(&self) -> Vec<ProfileCard> {
        let parts = &self.inner.parts;
        let mut left = Vec::new();
        for in_trash in [false, true] {
            match parts.store.profiles().list(in_trash).await {
                Ok(cards) => left.extend(cards),
                Err(error) => tracing::error!(%error, "nobody knows what is left to erase"),
            }
        }
        left.retain(|card| {
            card.kind == ProfileKind::Disposable
                && card.seal.is_none()
                && parts.folders.path(card.id).exists()
        });
        left
    }
}
