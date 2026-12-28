//! Profiles with a password as far as their browsers are concerned: nobody opens a profile while
//! its data are being encrypted, and nothing is encrypted while a browser works with it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hp_crypto::password::{self, Weakness};
use hp_domain::ProfileId;
use hp_domain::command::profiles::ProfilesOutput;
use hp_domain::command::seals::{
    PasswordCheck, ProfileCreateSealed, ProfilePassword, ProfileSeal, ProfileUnlock,
    ProfileUnlockOutput, ProfileUnseal, StillLocked,
};
use hp_domain::profile::{ProfileCard, ProfileKind, ProfileName};
use hp_domain::route::Password;
use hp_domain::session::{LaunchProblem, SealProblem, SessionState};
use hp_platform::sync::lock;
use zeroize::Zeroizing;

use super::held::Held;
use super::{Entry, SessionsService, Wishes, is_active};
use crate::error::CoreError;
use crate::seal::{Hears, Lockable, Opened, SealService};

/// How often the work with an archive tells how far it is.
const TELLS_EVERY: Duration = Duration::from_millis(100);

/// Keeps long work from telling how far it is at every step.
#[derive(Default)]
pub(super) struct Pace(Mutex<Option<Instant>>);

impl Pace {
    /// Whether to tell now.
    pub fn is_time(&self) -> bool {
        let mut told = lock(&self.0);
        let is_time = told.is_none_or(|told| told.elapsed() >= TELLS_EVERY);
        if is_time {
            *told = Some(Instant::now());
        }
        is_time
    }
}

fn refused(reason: &'static str) -> CoreError {
    CoreError::Invalid {
        field: "password",
        reason,
    }
}

/// Refuses a password that would not protect anything.
pub(crate) fn judge<'a>(
    password: &Password,
    names: impl IntoIterator<Item = &'a ProfileName>,
) -> Result<Zeroizing<String>, CoreError> {
    let mut known: Vec<&str> = names.into_iter().map(ProfileName::as_str).collect();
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

fn sealing(done: u64, whole: u64) -> SessionState {
    SessionState::Sealing { done, whole }
}

pub(super) fn is_sealing(state: &SessionState) -> bool {
    matches!(state, SessionState::Sealing { .. })
}

impl SessionsService {
    pub(super) fn seals(&self) -> &SealService {
        &self.inner.parts.seals
    }

    pub async fn cards(&self, ids: &[ProfileId]) -> Result<Vec<ProfileCard>, CoreError> {
        let mut cards = Vec::new();
        for id in ids {
            cards.push(self.inner.parts.store.profiles().get(*id).await?);
        }
        Ok(cards)
    }

    pub async fn check_password(&self, request: &PasswordCheck) -> Result<(), CoreError> {
        let cards = self.cards(&request.profile_ids).await?;
        judge(&request.password, cards.iter().map(|card| &card.name)).map(|_| ())
    }

    /// Gives the profiles a password. A disposable one keeps nothing there would be to protect.
    pub async fn seal(&self, request: ProfileSeal) -> Result<(), CoreError> {
        let mut cards = self.cards(&request.profile_ids).await?;
        cards.retain(|card| card.seal.is_none() && card.kind == ProfileKind::Persistent);
        let password = judge(&request.password, cards.iter().map(|card| &card.name))?;
        let ids: Vec<ProfileId> = cards.iter().map(|card| card.id).collect();
        if ids.is_empty() {
            return Ok(());
        }
        let held = self.hold_to_seal(&ids)?;
        let lock = self.seals().prepare(password).await?;
        self.give(held, ids, lock);
        Ok(())
    }

    /// Whatever may be wrong with the password is known before there is anything to protect.
    pub async fn create_sealed(
        &self,
        request: ProfileCreateSealed,
    ) -> Result<ProfilesOutput, CoreError> {
        let ProfileCreateSealed { create, password } = request;
        let is_kept = create.kind == ProfileKind::Persistent;
        let password = judge(&password, [&create.name])?;
        let lock = self.seals().prepare(password).await?;
        let created = self.inner.parts.profiles.create(create).await?;
        if is_kept {
            let ids: Vec<ProfileId> = created.profiles.iter().map(|card| card.id).collect();
            self.give(self.hold_to_seal(&ids)?, ids, lock);
        }
        Ok(created)
    }

    fn give(&self, mut held: Held, ids: Vec<ProfileId>, lock: Lockable) {
        let lock = Arc::new(lock);
        for id in ids {
            let lock = Arc::clone(&lock);
            self.work_on(&mut held, id, move |seals, hears| async move {
                let given = seals.give(id, &lock, hears).await;
                given.map_err(|problem| match problem {
                    // It has turned out to have a password, and its data are safe.
                    SealProblem::Locked => LaunchProblem::Locked,
                    other => LaunchProblem::NotSealed(other),
                })
            });
        }
    }

    pub async fn change_password(&self, request: ProfilePassword) -> Result<(), CoreError> {
        let mut cards = self.cards(&request.profile_ids).await?;
        cards.retain(|card| card.seal.is_some());
        let ids: Vec<ProfileId> = cards.iter().map(|card| card.id).collect();
        if !self.seals().fits(&ids, words(&request.old)).await? {
            return Err(refused("password_wrong"));
        }
        let password = judge(&request.new, cards.iter().map(|card| &card.name))?;
        let mut held = self.hold_to_seal(&ids)?;
        self.open_with(&ids, words(&request.old)).await?;
        let lock = Arc::new(self.seals().prepare(password).await?);
        for id in ids {
            let lock = Arc::clone(&lock);
            self.work_on(&mut held, id, move |seals, hears| async move {
                let changed = seals.change(id, &lock, hears).await;
                changed.map_err(LaunchProblem::PasswordNotChanged)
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
        let mut held = self.hold_to_seal(&ids)?;
        self.open_with(&ids, words(&request.password)).await?;
        for id in ids {
            self.work_on(&mut held, id, move |seals, hears| async move {
                seals.take(id, hears).await
            });
        }
        Ok(())
    }

    /// Opens what the password opens, and answers with it. What these profiles are pinned to is
    /// seen only now.
    async fn open_with(
        &self,
        ids: &[ProfileId],
        password: Zeroizing<String>,
    ) -> Result<Opened, CoreError> {
        let opened = self.seals().unlock(ids, password).await?;
        self.inner.parts.engines.leave_withdrawn().await?;
        Ok(opened)
    }

    pub async fn unlock(&self, request: ProfileUnlock) -> Result<ProfileUnlockOutput, CoreError> {
        let password = words(&request.password);
        let Opened { open, failed } = self.open_with(&request.profile_ids, password).await?;
        // What a crash has left of them has waited for this. Whoever is about to open one of them
        // has to find it in order.
        self.seal_late(&open).await?;
        self.wait_while(&request.profile_ids, is_sealing).await;
        let still_locked = |(profile_id, problem)| StillLocked {
            profile_id,
            problem,
        };
        Ok(ProfileUnlockOutput {
            profiles: self.cards(&open).await?,
            failed: failed.into_iter().map(still_locked).collect(),
        })
    }

    /// Seals those of the profiles that lie in the open though nobody works with them.
    async fn seal_late(&self, ids: &[ProfileId]) -> Result<(), CoreError> {
        for row in self.inner.parts.store.seals().list().await? {
            let id = row.profile_id;
            let is_waiting = ids.contains(&id) && self.seals().lies_open(&row);
            if is_waiting && self.seals().is_known(id) {
                self.seal_open(id);
            }
        }
        Ok(())
    }

    /// `ids`: nobody means everybody. What still lies in the open is sealed first.
    pub async fn lock(&self, ids: &[ProfileId]) -> Result<(), CoreError> {
        let rows = self.inner.parts.store.seals().list().await?;
        let mut wanted: HashMap<ProfileId, bool> = HashMap::new();
        for (id, entry) in &*self.entries() {
            // One that is getting its first password has no row yet.
            if is_sealing(&entry.state) {
                wanted.insert(*id, true);
            }
        }
        wanted.extend(
            rows.iter()
                .map(|row| (row.profile_id, self.seals().lies_open(row))),
        );
        for (id, is_open) in wanted {
            if !ids.is_empty() && !ids.contains(&id) {
                continue;
            }
            {
                // Whoever works with the profile looks for this under the same lock at the end.
                let entries = self.entries();
                self.seals().lock(id, is_open || is_active(&entries, id));
            }
            if is_open && self.seals().is_known(id) {
                self.seal_open(id);
            }
        }
        Ok(())
    }

    /// Locks what could not be locked while its data were on their way.
    pub(super) fn lock_at_last(&self, ids: Vec<ProfileId>) {
        let this = self.clone();
        tokio::spawn(async move {
            if let Err(error) = this.lock(&ids).await {
                tracing::error!(%error, "profiles stay unlocked");
            }
            this.tell_of_profiles();
        });
    }

    /// What a crash of the program has left open is sealed as soon as there is a key.
    pub fn seal_what_is_left(&self) {
        let this = self.clone();
        tokio::spawn(async move {
            let left_open = this.seals().left_open().await;
            if this.seals().has_learnt() {
                this.tell_of_profiles();
            }
            for id in left_open {
                tracing::info!(profile = %id, "the last start has left the profile open");
                this.seal_open(*id);
            }
            this.tell_of_waiting(this.seals().left_waiting().await);
        });
    }

    /// The data of these lie in the open until somebody gives their password.
    fn tell_of_waiting(&self, ids: &[ProfileId]) {
        for id in ids {
            let problem = LaunchProblem::NotSealed(SealProblem::Locked);
            let entry = Entry::new(SessionState::Failed(problem), Wishes::default());
            self.entries().entry(*id).or_insert(entry);
        }
        if !ids.is_empty() {
            self.tell();
        }
    }

    /// Of these new profiles something may lie here from before, and nobody has given their
    /// passwords yet.
    pub async fn look_at_new(&self, ids: &[ProfileId]) -> Result<(), CoreError> {
        let mut rows = self.inner.parts.store.seals().list().await?;
        rows.retain(|row| ids.contains(&row.profile_id) && self.seals().lies_open(row));
        let waiting: Vec<_> = rows.iter().map(|row| row.profile_id).collect();
        self.tell_of_waiting(&waiting);
        Ok(())
    }

    /// Whether the profile has a password and its data lie in the open all the same. Nobody puts
    /// that word aside: it goes with the data.
    pub(super) fn tells_of_open_data(&self, id: ProfileId, state: &SessionState) -> bool {
        let SessionState::Failed(LaunchProblem::NotSealed(problem)) = state else {
            return false;
        };
        // One that has not got its password yet has no key, and one a crash has left waits for it.
        let has_password = *problem == SealProblem::Locked || self.seals().is_known(id);
        has_password && self.inner.parts.folders.lies_open(id)
    }

    /// Seals what lies in the open. Whoever works with the profile does it at the end anyway.
    fn seal_open(&self, id: ProfileId) {
        if let Ok(mut held) = self.hold_to_seal(&[id]) {
            self.work_on(&mut held, id, |_, _| async { Ok(()) });
        }
    }

    /// Nobody opens the profiles from now on, even if the work begins only later.
    fn hold_to_seal(&self, ids: &[ProfileId]) -> Result<Held, CoreError> {
        let held = self.hold_all(ids, &sealing(0, 0))?;
        self.tell();
        Ok(held)
    }

    /// Work with the data of a profile that is held. As every session it ends with
    /// [`Self::finish`], which seals whatever lies in the open.
    fn work_on<W>(&self, held: &mut Held, id: ProfileId, work: impl FnOnce(SealService, Hears) -> W)
    where
        W: Future<Output = Result<(), LaunchProblem>> + Send + 'static,
    {
        if held.pass(id).is_none() {
            return;
        }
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
        let (this, pace) = (self.clone(), Pace::default());
        Arc::new(move |done, whole| {
            if pace.is_time() {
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

    /// The person closes the program: open data of a profile with a password would stay in the
    /// open until its next start. Answers with the profiles that have one.
    pub(super) async fn seal_before_the_end(&self) -> Vec<ProfileId> {
        let rows = self.inner.parts.store.seals().list().await;
        let rows = rows.unwrap_or_else(|error| {
            tracing::error!(%error, "cannot tell which profiles have a password");
            Vec::new()
        });
        let ids: Vec<ProfileId> = rows.into_iter().map(|row| row.profile_id).collect();
        // Those with a browser are sealed when it has closed.
        if let Err(error) = self.seal_late(&ids).await {
            tracing::error!(%error, "open data stay until the next start");
        }
        ids
    }
}

/// Why the data of a profile do not lie in the open.
pub(super) fn opening_problem(problem: SealProblem) -> LaunchProblem {
    match problem {
        SealProblem::Locked => LaunchProblem::Locked,
        other => LaunchProblem::NotOpened(other),
    }
}
