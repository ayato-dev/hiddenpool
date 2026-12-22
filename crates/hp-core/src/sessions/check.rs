//! A fingerprint checks itself (04 §11): a browser of its own with an empty folder, on the same
//! way, tells what a page sees. The data of the profile and its open browser are not touched.

use std::io::ErrorKind;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use hp_automation::{DriveError, Driver, Language};
use hp_domain::ProfileId;
use hp_domain::command::Ack;
use hp_domain::command::fingerprints::Checking;
use hp_domain::event::CoreEvent;
use hp_domain::identity::{Identity, Machine, SelfCheck};
use hp_domain::session::LaunchProblem;
use hp_platform::process::spawn_with_channel;
use serde_json::Value;

use super::{Browser, CLOSES_IN, LOOK_EVERY, SessionsService, Wishes, start_problem};
use crate::error::CoreError;

/// The first start of a browser reads fonts and builds caches.
const SPEAKS_IN: Duration = Duration::from_secs(90);
const ANSWERS_IN: Duration = Duration::from_secs(30);
/// Asked for the address of datagrams, as in a check of a proxy.
const STUN: &str = "stun.l.google.com:19302";

impl SessionsService {
    pub fn checking(&self, id: ProfileId) -> Option<Checking> {
        self.checks().get(&id).cloned()
    }

    /// Answers at once; [`Self::checking`] tells how far it is.
    pub async fn check_fingerprint(&self, id: ProfileId) -> Result<Ack, CoreError> {
        let card = self.inner.parts.store.profiles().get(id).await?;
        if card.deleted_at.is_some() {
            return Err(hp_store::StoreError::ProfileInTrash(id).into());
        }
        if self.checks().insert(id, Checking::Running) == Some(Checking::Running) {
            return Ok(Ack {});
        }
        self.tell_of_check();
        let this = self.clone();
        let work = tokio::spawn(async move { this.check(id).await });
        let this = self.clone();
        tokio::spawn(async move {
            let ended = work.await.unwrap_or_else(|error| {
                tracing::error!(profile = %id, %error, "a check fell over");
                Err(LaunchProblem::Internal)
            });
            match ended {
                Ok(()) => this.checks().remove(&id),
                Err(problem) => this.checks().insert(id, Checking::Failed { problem }),
            };
            this.tell_of_check();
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
        let (stranger, seen) = self.in_a_strange_browser(id, look).await?;
        let Stranger {
            identity,
            version,
            exit,
        } = stranger;
        let check = SelfCheck {
            checked_at: parts.clock.now_ms(),
            findings: hp_fingerprint::compare(&identity, &version, exit, &seen),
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
            is_check: true,
            ..Wishes::default()
        };
        let ready = parts.make_ready(id, &wishes, Arc::new(|_, _| true)).await?;
        let stranger = Stranger {
            identity: ready.identity.clone(),
            version: ready.browser_version().to_owned(),
            exit: ready.surroundings.exit,
        };
        let entrance = parts
            .network
            .open(
                ready.card.route_id,
                ready.listener_id,
                ready.surroundings.datagrams,
            )
            .await?;
        let folder = Folder(parts.folders.temporary());
        let prepared = parts.prepare(ready, folder.0.clone(), &entrance, true);
        let (spec, _) = prepared.await?;
        let started = spawn_with_channel(spec).await;
        let (child, channel) = started.map_err(|error| start_problem(id, &error))?;
        let (browser, refused) = Browser::started(child);
        entrance.hold(browser.identity());
        let language = match stranger.identity.machine {
            Machine::AliasMode { .. } => Language::Cdp,
            Machine::Camoucat { .. } => Language::Juggler,
        };
        let work = async {
            let driver = Driver::connect(channel, language, SPEAKS_IN).await?;
            work(driver).await
        };
        let done = tokio::select! {
            biased;
            Ok(reason) = refused => Err(LaunchProblem::Refused { reason }),
            done = work => done.map_err(|error| {
                tracing::warn!(profile = %id, %error, "a browser tells nothing about itself");
                LaunchProblem::Silent
            }),
            () = browser.stay_aside() => Err(LaunchProblem::Internal),
        };
        // It has been asked to close, or its channel is gone, and it closes for that too.
        let _ = tokio::time::timeout(CLOSES_IN, browser.exited()).await;
        browser.end();
        browser.everybody_left().await;
        Ok((stranger, done?))
    }

    fn tell_of_check(&self) {
        let parts = &self.inner.parts;
        let revision = parts.profiles.bump();
        // No subscriber is not an error: events are for whoever listens.
        let _ = parts.events.send(CoreEvent::ProfilesChanged { revision });
    }
}

/// The browser of a check.
pub struct Stranger {
    pub identity: Identity,
    pub version: String,
    pub exit: Option<IpAddr>,
}

async fn look(driver: Driver) -> Result<Value, DriveError> {
    let page = driver.page().await?;
    page.go_nowhere().await?;
    let script = hp_fingerprint::probe(STUN);
    let seen = page.evaluate(&script, ANSWERS_IN).await?;
    // It is ended anyway; closing only spares it the trouble.
    let _ = driver.close().await;
    Ok(seen)
}

/// Deleted when nobody needs it, even if the check has failed.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let path = std::mem::take(&mut self.0);
        tokio::task::spawn_blocking(move || delete(&path));
    }
}

/// Windows and antiviruses hold the files of a browser a moment longer than it runs.
fn delete(path: &Path) {
    const ATTEMPTS: usize = 20;
    for _ in 0..ATTEMPTS {
        match std::fs::remove_dir_all(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => std::thread::sleep(LOOK_EVERY),
            _ => return,
        }
    }
    tracing::warn!("the folder of a check stays until the next start");
}
