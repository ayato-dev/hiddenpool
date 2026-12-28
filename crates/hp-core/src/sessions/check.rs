//! A fingerprint checks itself (04 §11): a browser of its own with an empty folder, on the same
//! way, tells what a page sees. The data of the profile and its open browser are not touched.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hp_automation::{DriveError, Driver};
use hp_domain::command::Ack;
use hp_domain::command::fingerprints::Checking;
use hp_domain::identity::{Identity, SelfCheck};
use hp_domain::session::LaunchProblem;
use hp_domain::{ProfileId, RouteId};
use hp_fingerprint::Stand;
use hp_platform::files::{patiently, remove_folder};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::{Purpose, SessionsService, Wishes};
use crate::error::CoreError;

const ANSWERS_IN: Duration = Duration::from_secs(30);
/// Asked for the address of datagrams, as in a check of a proxy.
const STUN: &str = "stun.cloudflare.com:3478";
/// The same where it sees the address of this computer: whoever sees that has to see no profile
/// behind a proxy.
const OWN_STUN: &str = "stun.l.google.com:19302";

impl SessionsService {
    pub fn checking(&self, id: ProfileId) -> Option<Checking> {
        self.checks().get(&id).cloned()
    }

    /// Answers at once; [`Self::checking`] tells how far it is.
    pub async fn check_fingerprint(&self, id: ProfileId) -> Result<Ack, CoreError> {
        self.usable(id).await?;
        if self.checks().insert(id, Checking::Running) == Some(Checking::Running) {
            return Ok(Ack {});
        }
        self.tell_of_profiles();
        let this = self.clone();
        let work = tokio::spawn(async move { this.check(id).await });
        let this = self.clone();
        tokio::spawn(async move {
            let ended = work.await.unwrap_or_else(|error| {
                tracing::error!(profile = %id, %error, "a check fell over");
                Err(LaunchProblem::Internal)
            });
            {
                let mut checks = this.checks();
                match (ended, checks.get_mut(&id)) {
                    (Err(problem), Some(checking)) => *checking = Checking::Failed { problem },
                    (Ok(()), _) => {
                        checks.remove(&id);
                    }
                    // The profile has gone to the bin meanwhile, and nobody asks about it.
                    (Err(_), None) => {}
                }
            }
            this.tell_of_profiles();
        });
        Ok(Ack {})
    }

    async fn check(&self, id: ProfileId) -> Result<(), LaunchProblem> {
        let _turn = self.inner.turn.lock().await;
        let parts = &self.inner.parts;
        let internal = |error: hp_store::StoreError| {
            tracing::error!(profile = %id, %error, "a check cannot use the store");
            LaunchProblem::Internal
        };
        let (own, _) = parts.store.identities().get(id).await.map_err(internal)?;
        let card = parts.store.profiles().get(id).await.map_err(internal)?;
        let shows_computer = card.route_id == RouteId::DIRECT && !parts.checks.is_hidden();
        let stun = if shows_computer { OWN_STUN } else { STUN };
        let looks = move |driver| look(driver, stun);
        let (stranger, seen) = self.in_a_strange_browser(id, looks).await?;
        let Stranger { identity, stand } = stranger;
        let check = SelfCheck {
            checked_at: parts.clock.now_ms(),
            findings: hp_fingerprint::compare(&identity, &stand, &seen),
        };
        let noted = parts.store.identities().note_check(id, own, check).await;
        noted.map_err(internal)
    }

    /// Does the `work` in a browser that has the fingerprint and the way of the profile and
    /// nothing else of it. Nobody sees its window.
    pub async fn in_a_strange_browser<W, T>(
        &self,
        id: ProfileId,
        work: impl FnOnce(Driver) -> W + Send,
    ) -> Result<(Stranger, T), LaunchProblem>
    where
        W: Future<Output = Result<T, DriveError>> + Send,
    {
        let parts = &self.inner.parts;
        let wishes = Wishes {
            purpose: Purpose::Check,
            ..Wishes::default()
        };
        let ready = parts.make_ready(id, &wishes, Arc::new(|_, _| true)).await?;
        let stranger = Stranger {
            identity: ready.identity.clone(),
            stand: Stand {
                browser: ready.browser_version().to_owned(),
                exit: ready.surroundings.exit,
                has_place: ready.surroundings.point().is_some(),
                monitor: ready.monitor,
            },
        };
        let entrance = parts.entrance(&ready).await?;
        let folder = Folder(parts.folders.temporary());
        let nobody_stops_it = CancellationToken::new();
        let done = self.unseen(ready, entrance, folder.0.clone(), &nobody_stops_it, work);
        Ok((stranger, done.await?))
    }
}

/// The browser of a check.
pub struct Stranger {
    pub identity: Identity,
    pub stand: Stand,
}

async fn look(driver: Driver, stun: &str) -> Result<Value, DriveError> {
    let page = driver.open().await?;
    let asked = page.go_nowhere().await?;
    let script = hp_fingerprint::probe(stun);
    let mut seen = page.evaluate(&script, ANSWERS_IN).await?;
    if seen.is_object() {
        seen["asked"] = asked;
    }
    // It is ended anyway; closing only spares it the trouble.
    let _ = driver.close().await;
    Ok(seen)
}

/// Deleted when nobody needs it, even if the check has failed.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let path = std::mem::take(&mut self.0);
        tokio::task::spawn_blocking(move || {
            if let Err(error) = patiently(|| remove_folder(&path)) {
                tracing::warn!(%error, "the folder of a check stays until the next start");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use hp_net::check::Services;

    use super::*;

    /// Whoever sees both would know who is behind a profile.
    #[test]
    fn a_browser_asks_whom_a_check_asks() {
        let asks = |servers: &[hp_net::Target], one: &str| {
            let mut names = servers.iter().map(|it| format!("{}:{}", it.host, it.port));
            names.any(|name| name == one)
        };
        let Services { own, hidden } = Services::default();
        assert!(asks(&own.stun, OWN_STUN) && asks(&hidden.stun, STUN));
    }
}
