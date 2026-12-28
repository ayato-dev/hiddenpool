//! The browsers profiles need. Whoever opens a profile in the window waits for its browser when
//! that is on its way, and nobody remembers a trouble with a browser that is in order again.

use std::collections::HashSet;

use hp_domain::ProfileId;
use hp_domain::command::fingerprints::Checking;
use hp_domain::session::{LaunchProblem, SessionState};

use super::ready::internal;
use super::{SessionsService, Wishes};

fn is_failed_open(state: &SessionState) -> bool {
    matches!(state, SessionState::Failed(problem) if problem.is_about_browser())
}

fn is_failed_check(checking: &Checking) -> bool {
    matches!(checking, Checking::Failed { problem } if problem.is_about_browser())
}

impl SessionsService {
    /// Waits until nothing goes on with the browser of the profile. Whether it is there then is
    /// for the start to find out.
    pub(super) async fn await_browser(
        &self,
        id: ProfileId,
        wishes: &Wishes,
    ) -> Result<(), LaunchProblem> {
        let parts = &self.inner.parts;
        let card = parts.store.profiles().get(id).await.map_err(internal(id))?;
        let is_busy = || {
            let version = card.engine_version.as_ref();
            version.is_some_and(|version| parts.engines.packages.is_busy(&card.engine, version))
        };
        if is_busy() {
            // Nobody waits for minutes only to be refused.
            parts.may_open(&card, wishes).await?;
            self.set(id, SessionState::AwaitsBrowser);
            // The packages live as long as this service, so there is always somebody to tell.
            let _ = parts
                .engines
                .packages
                .ends()
                .wait_for(|()| !is_busy())
                .await;
            self.set(id, SessionState::Queued);
        }
        Ok(())
    }

    /// Looks after every work with a browser which profiles have failed only because of it, and
    /// which have waited for it. Call once at the start.
    pub fn follow_browsers(&self) {
        let this = self.clone();
        let mut ends = this.inner.parts.engines.packages.ends();
        tokio::spawn(async move {
            loop {
                this.give_newest_at_last(None).await;
                if ends.changed().await.is_err() {
                    return;
                }
                this.forget_browser_troubles().await;
            }
        });
    }

    /// Profiles whose next start would find its browser are simply closed.
    pub(super) async fn forget_browser_troubles(&self) {
        let troubled: HashSet<ProfileId> = {
            let (entries, checks) = (self.entries(), self.checks());
            let opens = entries
                .iter()
                .filter(|(_, entry)| is_failed_open(&entry.state));
            let checks = checks
                .iter()
                .filter(|(_, checking)| is_failed_check(checking));
            let ids = opens.map(|(id, _)| *id);
            ids.chain(checks.map(|(id, _)| *id)).collect()
        };
        let mut cured = HashSet::new();
        for id in troubled {
            if !self.lacks_browser(id).await {
                cured.insert(id);
            }
        }
        if cured.is_empty() {
            return;
        }
        // Some may have been opened again meanwhile.
        self.entries()
            .retain(|id, entry| !(cured.contains(id) && is_failed_open(&entry.state)));
        self.checks()
            .retain(|id, checking| !(cured.contains(id) && is_failed_check(checking)));
        self.tell();
        self.tell_of_profiles();
    }

    async fn lacks_browser(&self, id: ProfileId) -> bool {
        let parts = &self.inner.parts;
        // A profile that is gone needs nothing, and a locked one asks for its password first.
        let card = parts.store.profiles().get(id).await;
        let Some(card) = card.ok().filter(|card| !card.is_locked()) else {
            return false;
        };
        let found = parts.program(&card, &Wishes::default()).await;
        found.is_err_and(|problem| problem.is_about_browser())
    }
}
