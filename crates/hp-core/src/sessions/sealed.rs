//! Profiles with a password as far as their browsers are concerned: nobody opens a profile while
//! its data are being encrypted, and nothing is encrypted while a browser works with it.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use hp_crypto::password::{self, Weakness};
use hp_domain::ProfileId;
use hp_domain::command::seals::{ProfilePassword, ProfileSeal, ProfileUnlock, ProfileUnseal};
use hp_domain::event::CoreEvent;
use hp_domain::profile::{ProfileCard, ProfileKind};
use hp_domain::route::Password;
use hp_domain::session::{LaunchProblem, SealProblem, SessionState};
use zeroize::Zeroizing;

use super::{Entry, SessionsService, Wishes};
use crate::error::CoreError;
use crate::seal::{Hears, SealService};

/// How often the work with an archive tells how far it is.
const TELLS_EVERY: Duration = Duration::from_millis(100);

fn refused(reason: &'static str) -> CoreError {
    CoreError::Invalid {
        field: "password",
        reason,
    }
}

/// Refuses a password that would not protect anything.
fn judge(password: &Password, cards: &[ProfileCard]) -> Result<Zeroizing<String>, CoreError> {
    let mut known: Vec<&str> = cards.iter().map(|card| card.name.as_str()).collect();
    known.push("hiddenpool");
    password::judge(password.expose(), &known).map_err(|weakness| {
        refused(match weakness {
            Weakness::Short => "password_short",
            Weakness::Long => "password_long",
            Weakness::Guessable => "password_guessable",
        })
    })?;
    Ok(Zeroizing::new(password.expose().to_owned()))
}

fn words(password: &Password) -> Zeroizing<String> {
    Zeroizing::new(password.expose().to_owned())
}

impl SessionsService {
    fn seals(&self) -> &SealService {
        &self.inner.parts.seals
    }

    async fn cards(&self, ids: &[ProfileId]) -> Result<Vec<ProfileCard>, CoreError> {
        let mut cards = Vec::new();
        for id in ids {
            cards.push(self.inner.parts.store.profiles().get(*id).await?);
        }
        Ok(cards)
    }

    /// Gives the profiles a password. A disposable one keeps nothing there would be to protect.
    pub async fn seal(&self, request: ProfileSeal) -> Result<(), CoreError> {
        let mut cards = self.cards(&request.profile_ids).await?;
        cards.retain(|card| card.seal.is_none() && card.kind == ProfileKind::Persistent);
        let password = judge(&request.password, &cards)?;
        let lock = Arc::new(self.seals().prepare(password).await?);
        for card in cards {
            let lock = Arc::clone(&lock);
            self.work_on(card.id, move |seals, hears| async move {
                let given = seals.give(card.id, &lock, hears).await;
                given.map_err(LaunchProblem::NotSealed)
            });
        }
        Ok(())
    }

    pub async fn change_password(&self, request: ProfilePassword) -> Result<(), CoreError> {
        let mut cards = self.cards(&request.profile_ids).await?;
        cards.retain(|card| card.seal.is_some());
        let ids: Vec<ProfileId> = cards.iter().map(|card| card.id).collect();
        if !self.seals().fits(&ids, words(&request.old)).await? {
            return Err(refused("password_wrong"));
        }
        let password = judge(&request.new, &cards)?;
        self.seals().unlock(&ids, words(&request.old)).await?;
        let lock = Arc::new(self.seals().prepare(password).await?);
        for id in ids {
            let lock = Arc::clone(&lock);
            self.work_on(id, move |seals, hears| async move {
                let changed = seals.change(id, &lock, hears).await;
                changed.map_err(LaunchProblem::NotSealed)
            });
        }
        Ok(())
    }

    /// Takes the password away.
    pub async fn unseal(&self, request: ProfileUnseal) -> Result<(), CoreError> {
        let ids = request.profile_ids;
        if !self.seals().fits(&ids, words(&request.password)).await? {
            return Err(refused("password_wrong"));
        }
        self.seals().unlock(&ids, words(&request.password)).await?;
        for id in ids {
            self.work_on(id, move |seals, hears| async move {
                let taken = seals.take(id, hears).await;
                taken.map_err(LaunchProblem::NotOpened)
            });
        }
        Ok(())
    }

    /// Answers with the profiles that are open now.
    pub async fn unlock(&self, request: ProfileUnlock) -> Result<Vec<ProfileCard>, CoreError> {
        let password = words(&request.password);
        let opened = self.seals().unlock(&request.profile_ids, password).await?;
        self.cards(&opened).await
    }

    /// `ids`: nobody means everybody. What still lies in the open is sealed first.
    pub async fn lock(&self, ids: &[ProfileId]) -> Result<(), CoreError> {
        for row in self.inner.parts.store.seals().list().await? {
            let id = row.profile_id;
            if !ids.is_empty() && !ids.contains(&id) {
                continue;
            }
            let is_active = {
                let entries = self.entries();
                entries
                    .get(&id)
                    .is_some_and(|entry| entry.state.is_active())
            };
            self.seals().lock(id, is_active || row.is_open);
            if row.is_open && !is_active && self.seals().is_known(id) {
                self.work_on(id, |_, _| async { Ok(()) });
            }
        }
        Ok(())
    }

    /// What a crash of the program has left open is sealed as soon as there is a key.
    pub fn seal_what_is_left(&self) {
        let this = self.clone();
        tokio::spawn(async move {
            for id in this.seals().left_open().await {
                tracing::info!(profile = %id, "the last start has left the profile open");
                this.work_on(*id, |_, _| async { Ok(()) });
            }
        });
    }

    /// Work with the data of a closed profile. As every session it ends with [`Self::finish`],
    /// which seals whatever lies in the open.
    fn work_on<W>(&self, id: ProfileId, work: impl FnOnce(SealService, Hears) -> W)
    where
        W: Future<Output = Result<(), LaunchProblem>> + Send + 'static,
    {
        let sealing = |done, whole| SessionState::Sealing { done, whole };
        {
            let mut entries = self.entries();
            let entry = entries.get(&id);
            if entry.is_some_and(|entry| entry.state.is_active()) {
                return;
            }
            let entry = Entry {
                state: sealing(0, 0),
                wishes: Wishes::default(),
                record: None,
                network: None,
            };
            entries.insert(id, entry);
        }
        self.tell();
        let work = work(self.seals().clone(), self.hears(id, sealing, || true));
        self.see_to_the_end(id, move |this| async move {
            let ended = work.await;
            this.tell_of_profiles();
            ended
        });
    }

    /// Shows how far the work is, and asks `goes_on` whether it is still wanted.
    pub(super) fn hears(
        &self,
        id: ProfileId,
        state: fn(u64, u64) -> SessionState,
        goes_on: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Hears {
        let (this, told) = (self.clone(), Mutex::new(None::<Instant>));
        Arc::new(move |done, whole| {
            let is_time = {
                let mut told = told.lock().unwrap_or_else(PoisonError::into_inner);
                let is_time = told.is_none_or(|told| told.elapsed() >= TELLS_EVERY);
                if is_time {
                    *told = Some(Instant::now());
                }
                is_time
            };
            if is_time {
                this.set(id, state(done, whole));
            }
            goes_on()
        })
    }

    /// Seals what the browser has left. Nothing is worse than data in the open, so that problem
    /// is told instead of the other.
    pub(super) async fn seal_again(
        &self,
        id: ProfileId,
        ended: Result<(), LaunchProblem>,
    ) -> Result<(), LaunchProblem> {
        let sealing = |done, whole| SessionState::Sealing { done, whole };
        match self
            .seals()
            .close(id, self.hears(id, sealing, || true))
            .await
        {
            Ok(false) => ended,
            Ok(true) => {
                self.tell_of_profiles();
                ended
            }
            Err(problem) => Err(LaunchProblem::NotSealed(problem)),
        }
    }

    fn tell_of_profiles(&self) {
        let parts = &self.inner.parts;
        let revision = parts.profiles.bump();
        let _ = parts.events.send(CoreEvent::ProfilesChanged { revision });
    }

    /// The person closes the program: open data of a profile with a password would stay in the
    /// open until its next start.
    pub(super) async fn with_password(&self) -> Vec<ProfileId> {
        let rows = self.inner.parts.store.seals().list().await;
        let rows = rows.unwrap_or_else(|error| {
            tracing::error!(%error, "cannot tell which profiles have a password");
            Vec::new()
        });
        rows.into_iter().map(|row| row.profile_id).collect()
    }
}

/// A person who has stopped an opening has not met a problem.
pub(super) fn opening_problem(problem: SealProblem) -> LaunchProblem {
    match problem {
        SealProblem::Locked => LaunchProblem::Locked,
        other => LaunchProblem::NotOpened(other),
    }
}
