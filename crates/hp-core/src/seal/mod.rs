//! Profiles with a password (09 §7, §9, §10): given, taken, changed and asked for, and what a
//! crash of the program leaves behind.

pub(crate) mod files;
#[cfg(all(test, feature = "test-support"))]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hp_crypto::envelope::{DataKey, Envelope, KeyId};
use hp_crypto::password::Effort;
use hp_crypto::{CryptoError, Key};
use hp_domain::profile::{ProfileCard, ProfileKind};
use hp_domain::session::{LaunchProblem, SealProblem};
use hp_domain::{Clock, ProfileId};
use hp_store::{SealRow, Store, StoreError, Unlocked, Vault, Written};
use tokio::sync::{Mutex as AsyncMutex, OnceCell, OwnedMutexGuard, Semaphore};
use zeroize::Zeroizing;

use self::files::Contents;
use crate::error::CoreError;
use crate::profiles::ProfileFolders;

/// The disk is the narrow place, not the processor.
const AT_ONCE: usize = 2;

/// Hears how many bytes are done of how many, and answers whether to go on.
pub(crate) type Hears = Arc<dyn Fn(u64, u64) -> bool + Send + Sync>;

struct Inner {
    store: Store,
    vault: Vault,
    folders: ProfileFolders,
    clock: Arc<dyn Clock>,
    slots: Semaphore,
    /// How hard this computer works on a password; measured with the first one.
    effort: OnceCell<Effort>,
    measure: Measure,
    /// Open profiles whose key is to be forgotten as soon as they are sealed.
    leaving: Mutex<HashSet<ProfileId>>,
    /// Just unpacked, and no browser has touched them: they need no new archive.
    fresh: Mutex<HashSet<ProfileId>>,
    /// Whoever works with the files of a profile does it alone.
    turns: Mutex<HashMap<ProfileId, Arc<AsyncMutex<()>>>>,
    /// Their open data have been through the end of the last run, and maybe through a power
    /// failure. The archive from before stays until somebody has opened the one made of them.
    survivors: Mutex<HashSet<ProfileId>>,
    /// Profiles whose browser has outlived the last run of the program.
    running: Vec<ProfileId>,
    /// What the last run has left has been put in order; these can be sealed now.
    left_open: OnceCell<Vec<ProfileId>>,
    has_learnt: AtomicBool,
}

pub(crate) type Measure = fn() -> Result<Effort, CryptoError>;

/// What the service works with.
pub(crate) struct SealParts {
    pub store: Store,
    pub vault: Vault,
    pub folders: ProfileFolders,
    pub clock: Arc<dyn Clock>,
    pub running: Vec<ProfileId>,
    pub measure: Measure,
}

/// A cheap handle; clones share one state.
#[derive(Clone)]
pub(crate) struct SealService {
    inner: Arc<Inner>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn of_store(id: ProfileId, error: &StoreError) -> SealProblem {
    if matches!(error, StoreError::Locked(_)) {
        return SealProblem::Locked;
    }
    tracing::error!(profile = %id, %error, "the database does not take a sealed profile");
    SealProblem::Disk
}

/// Runs blocking work with files; a panic in it is a fault of the disk for whoever asks.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, SealProblem> + Send + 'static,
) -> Result<T, SealProblem> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| {
            tracing::error!(%error, "work with an archive fell over");
            Err(SealProblem::Disk)
        })
}

impl SealService {
    pub fn new(parts: SealParts) -> Self {
        let SealParts {
            store,
            vault,
            folders,
            clock,
            running,
            measure,
        } = parts;
        Self {
            inner: Arc::new(Inner {
                store,
                vault,
                folders,
                clock,
                slots: Semaphore::new(AT_ONCE),
                effort: OnceCell::new(),
                measure,
                leaving: Mutex::default(),
                fresh: Mutex::default(),
                turns: Mutex::default(),
                survivors: Mutex::default(),
                running,
                left_open: OnceCell::new(),
                has_learnt: AtomicBool::new(false),
            }),
        }
    }

    /// Until the turn is over nobody else touches the files of the profile. It goes along with
    /// the work: whoever has asked for that may not wait for its end.
    async fn turn(&self, id: ProfileId) -> Result<OwnedMutexGuard<()>, SealProblem> {
        let turn = {
            let mut turns = locked(&self.inner.turns);
            Arc::clone(turns.entry(id).or_default())
        };
        let turn = turn.lock_owned().await;
        self.bring_in(id).await?;
        Ok(turn)
    }

    /// The files of a new profile may still lie beside their place: a crash came in between, or
    /// something has held them.
    async fn bring_in(&self, id: ProfileId) -> Result<(), SealProblem> {
        let folders = &self.inner.folders;
        if !folders.is_aside(id) {
            return Ok(());
        }
        let _alone = folders.alone().await;
        // Of a deleted profile they are on their way out.
        let is_known = self.inner.store.profiles().get(id).await.is_ok();
        if is_known && !folders.put_back(&[id]) {
            return Err(SealProblem::Busy);
        }
        Ok(())
    }

    /// Makes a key of the password. It takes about a second.
    async fn key_of(effort: Effort, password: &Arc<Zeroizing<String>>) -> Result<Key, CoreError> {
        let password = Arc::clone(password);
        let key = tokio::task::spawn_blocking(move || effort.key(&password)).await?;
        Ok(key.map_err(StoreError::from)?)
    }

    async fn new_effort(&self) -> Result<Effort, CoreError> {
        let measure = self.inner.measure;
        let measured = self.inner.effort.get_or_try_init(|| async {
            let effort = tokio::task::spawn_blocking(measure).await?;
            Ok::<_, CoreError>(effort.map_err(StoreError::from)?)
        });
        Ok(measured.await?.again().map_err(StoreError::from)?)
    }

    /// Opens what this password opens, and every other profile it was given to together with
    /// them. Answers with the profiles that are open now.
    pub async fn unlock(
        &self,
        ids: &[ProfileId],
        password: Zeroizing<String>,
    ) -> Result<Vec<ProfileId>, CoreError> {
        self.left_open().await;
        let (seals, password) = (self.inner.store.seals(), Arc::new(password));
        let all = seals.list().await?;
        let mut keys: HashMap<Vec<u8>, Arc<Key>> = HashMap::new();
        let wanted = all.iter().filter(|row| ids.contains(&row.profile_id));
        for row in wanted.filter(|row| seals.key(row.profile_id).is_none()) {
            let effort = row.envelope.effort;
            // The same salt means the same key, and a second of waiting less.
            if let std::collections::hash_map::Entry::Vacant(entry) =
                keys.entry(effort.salt.to_vec())
            {
                entry.insert(Arc::new(Self::key_of(effort, &password).await?));
            }
        }
        let mut open = Vec::new();
        for row in &all {
            let Some(key) = keys.get(&row.envelope.effort.salt[..]) else {
                continue;
            };
            match row.envelope.open(key) {
                Ok(data) => {
                    let id = row.profile_id;
                    let key = Arc::new(Unlocked::new(data, Some(Arc::clone(key)))?);
                    if let Err(problem) = self.complete(row, &key).await {
                        // The others have nothing to do with it.
                        tracing::error!(profile = %id, ?problem, "a profile stays locked");
                        continue;
                    }
                    seals.unlock(id, key);
                    open.push(id);
                }
                Err(CryptoError::DoesNotOpen) => {}
                Err(error) => return Err(StoreError::from(error).into()),
            }
        }
        let known = ids.iter().filter(|id| seals.key(**id).is_some());
        open.extend(
            known
                .copied()
                .filter(|id| !open.contains(id))
                .collect::<Vec<_>>(),
        );
        locked(&self.inner.leaving).retain(|id| !open.contains(id));
        Ok(open)
    }

    /// What the password hides may speak of another computer, and after [`Self::learn`] it is only
    /// in the archive.
    async fn complete(&self, row: &SealRow, key: &Arc<Unlocked>) -> Result<(), SealProblem> {
        if row.has_hidden && !row.is_new_here {
            return Ok(());
        }
        let (id, generation) = (row.profile_id, row.generation);
        let settings = if row.has_hidden {
            None
        } else {
            let (folders, key) = (self.inner.folders.clone(), Arc::clone(key));
            let settings = move || files::settings(&folders, id, generation, &key.key);
            Some(blocking(settings).await?)
        };
        let seals = self.inner.store.seals();
        let completed = seals.complete(id, Arc::clone(key), settings).await;
        completed.map_err(|error| of_store(id, &error))
    }

    /// Whoever sits down at the computer has to know the password again. A profile that lies
    /// open goes on, and its key is forgotten when it is sealed.
    pub fn lock(&self, id: ProfileId, is_open: bool) {
        locked(&self.inner.leaving).insert(id);
        if !is_open {
            self.leave(id);
        }
    }

    /// Whether somebody has locked the profile while it could not be locked at once.
    pub fn is_leaving(&self, id: ProfileId) -> bool {
        locked(&self.inner.leaving).contains(&id)
    }

    /// Nobody works with the profile any more. Whether its key is forgotten now.
    pub fn leave(&self, id: ProfileId) -> bool {
        let is_leaving = locked(&self.inner.leaving).remove(&id);
        if is_leaving {
            self.inner.store.seals().lock(id);
        }
        is_leaving
    }

    pub fn is_known(&self, id: ProfileId) -> bool {
        self.inner.store.seals().key(id).is_some()
    }

    /// The sealed part of the profile; `None` when it has no password.
    async fn row(&self, id: ProfileId) -> Result<Option<SealRow>, SealProblem> {
        let row = self.inner.store.seals().get(id).await;
        row.map_err(|error| of_store(id, &error))
    }

    /// Before a browser starts: its data lie in the folder of the profile afterwards.
    pub async fn open(&self, id: ProfileId, hears: Hears) -> Result<(), SealProblem> {
        self.left_open().await;
        let turn = self.turn(id).await?;
        let Some(row) = self.row(id).await? else {
            // The start may have met something that held the archives.
            let is_sealed = self.learn(id, None).await?;
            return if is_sealed {
                Err(SealProblem::Locked)
            } else {
                Ok(())
            };
        };
        let seals = self.inner.store.seals();
        let unlocked = seals.key(id).ok_or(SealProblem::Locked)?;
        let folders = self.inner.folders.clone();
        // What lies in the open is never older than the archive: the start of the program has
        // taken away whatever is.
        let is_there = folders.path(id).exists();
        if row.is_open && is_there {
            return Ok(());
        }
        let is_disposable = self.is_disposable(id).await?;
        let _slot = self.inner.slots.acquire().await;
        // Without the key of the secrets the profile opens all the same. Only a crash is worse
        // then: somebody has to give the password before it is sealed again.
        let vault = self.inner.vault.key().await;
        let vault = vault.inspect_err(|error| tracing::warn!(%error, "no key for a crash"));
        let opens = seals.opens(id, vault.ok()).await;
        opens.map_err(|error| of_store(id, &error))?;
        if is_there {
            return Ok(());
        }
        locked(&self.inner.fresh).insert(id);
        let opened = blocking(move || {
            let _turn = turn;
            let generation = if is_disposable {
                0
            } else {
                files::to_open(&folders, id, row.generation, unlocked.key.id)?
            };
            let mut hears = |done, whole| hears(done, whole);
            files::unpack(
                &folders,
                id,
                generation,
                &unlocked.key,
                row.open_bytes,
                &mut hears,
            )
        });
        let opened = opened.await;
        if opened.is_err() {
            locked(&self.inner.fresh).remove(&id);
            self.stays_sealed(id).await;
        }
        opened
    }

    /// A browser is about to change the data.
    pub fn touched(&self, id: ProfileId) {
        locked(&self.inner.fresh).remove(&id);
    }

    async fn stays_sealed(&self, id: ProfileId) {
        if let Err(error) = self.inner.store.seals().stays_sealed(id).await {
            tracing::error!(profile = %id, %error, "a sealed profile looks open");
        }
    }

    /// After the browser has ended: seals what it has left. On failure the data stay where they
    /// are, and the next closing or the next start seals them. `false`: there was nothing to do.
    pub async fn close(&self, id: ProfileId, hears: Hears) -> Result<bool, SealProblem> {
        self.left_open().await;
        let _turn = self.turn(id).await?;
        let Some(row) = self.row(id).await? else {
            return Ok(false);
        };
        if !row.is_open {
            // Another program has held the open data when they were sealed.
            let is_left = self.inner.folders.path(id).exists();
            if is_left {
                self.tidy(&row).await?;
            }
            return Ok(is_left);
        }
        let seals = self.inner.store.seals();
        let is_fresh = locked(&self.inner.fresh).remove(&id);
        if is_fresh || !self.inner.folders.path(id).exists() {
            // The browser has not started after all, or somebody has deleted its data. An empty
            // archive must not take the place of the one that has them.
            let folders = self.inner.folders.clone();
            blocking(move || files::drop_open(&folders, id)).await?;
            self.stays_sealed(id).await;
            return Ok(true);
        }
        let unlocked = seals.key(id).ok_or(SealProblem::Locked)?;
        let _slot = self.inner.slots.acquire().await;
        let written = if self.is_disposable(id).await? {
            // It leaves nothing behind.
            Written::default()
        } else {
            let next = files::next(&self.inner.folders, id, row.generation);
            let written = self.pack(id, next, row.envelope, Arc::clone(&unlocked), hears);
            written.await?
        };
        let sealed = seals.sealed(id, written).await;
        sealed.map_err(|error| of_store(id, &error))?;
        let is_survivor = locked(&self.inner.survivors).remove(&id);
        let kept = match written.generation {
            0 => Vec::new(),
            new if is_survivor => {
                let own = files::own(&self.inner.folders, id, unlocked.key.id);
                [vec![new], own].concat()
            }
            new => vec![new],
        };
        self.clear_up(id, kept).await?;
        Ok(true)
    }

    async fn pack(
        &self,
        id: ProfileId,
        generation: u64,
        envelope: Envelope,
        unlocked: Arc<Unlocked>,
        hears: Hears,
    ) -> Result<Written, SealProblem> {
        let settings = self.inner.store.seals().settings(id).await;
        let settings = settings.map_err(|error| of_store(id, &error))?;
        let engine = self.card(id).await?.engine;
        // Counting the files takes a moment of its own.
        hears(0, 0);
        let (folders, now) = (self.inner.folders.clone(), self.inner.clock.now_ms());
        blocking(move || {
            let contents = Contents {
                envelope,
                generation,
                now,
                settings: &settings,
                is_left_out: &|name| hp_engines::is_made_again(&engine, name),
            };
            let mut hears = |done, whole| hears(done, whole);
            files::pack(&folders, id, &unlocked.key, &contents, &mut hears)
        })
        .await
    }

    async fn is_disposable(&self, id: ProfileId) -> Result<bool, SealProblem> {
        Ok(self.card(id).await?.kind == ProfileKind::Disposable)
    }

    async fn card(&self, id: ProfileId) -> Result<ProfileCard, SealProblem> {
        let card = self.inner.store.profiles().get(id).await;
        card.map_err(|error| of_store(id, &error))
    }

    /// Everything is in the archives with these numbers: the open data and other archives may go.
    async fn clear_up(&self, id: ProfileId, archives: Vec<u64>) -> Result<(), SealProblem> {
        let folders = self.inner.folders.clone();
        blocking(move || {
            files::keep_only(&folders, id, &archives);
            files::drop_open(&folders, id)
        })
        .await
    }

    /// Takes away what a sealed profile does not need. A database older than the files must not
    /// throw away the only data there are.
    async fn tidy(&self, row: &SealRow) -> Result<(), SealProblem> {
        let id = row.profile_id;
        let own = files::own(&self.inner.folders, id, row.envelope.key_id);
        if own.first() == Some(&row.generation) {
            self.clear_up(id, own).await?;
        }
        Ok(())
    }

    /// Whether something of the profile is in the open, even if the database knows better.
    pub fn lies_open(&self, row: &SealRow) -> bool {
        row.is_open || self.inner.folders.path(row.profile_id).exists()
    }

    /// One key for all the profiles a password is given to at once: it is asked for once too.
    pub async fn prepare(&self, password: Zeroizing<String>) -> Result<Lockable, CoreError> {
        let effort = self.new_effort().await?;
        let key = Self::key_of(effort, &Arc::new(password)).await?;
        Ok(Lockable {
            effort,
            key: Arc::new(key),
        })
    }

    /// Gives an ordinary profile a password. Until the archive is whole it stays as it was.
    pub async fn give(
        &self,
        id: ProfileId,
        with: &Lockable,
        hears: Hears,
    ) -> Result<(), SealProblem> {
        let _turn = self.turn(id).await?;
        if self.row(id).await?.is_some() {
            // Its data are in an archive, and an empty one must not take the place of that.
            return Ok(());
        }
        let _slot = self.inner.slots.acquire().await;
        let (envelope, unlocked) = with.new_key(id)?;
        files::spare(&self.inner.folders, id, self.inner.clock.now_ms())?;
        let generation = files::next(&self.inner.folders, id, 0);
        let packed = self.pack(
            id,
            generation,
            envelope.clone(),
            Arc::clone(&unlocked),
            hears,
        );
        let written = packed.await?;
        let given = self.takes_over(id, envelope, unlocked, written).await;
        if given.is_err() && matches!(self.row(id).await, Ok(None)) {
            files::drop_archives(&self.inner.folders, id);
        }
        given
    }

    /// Another password and another key: whoever has an old copy and knows the old password
    /// cannot open what comes after.
    pub async fn change(
        &self,
        id: ProfileId,
        with: &Lockable,
        hears: Hears,
    ) -> Result<(), SealProblem> {
        self.left_open().await;
        let _turn = self.turn(id).await?;
        let _slot = self.inner.slots.acquire().await;
        let row = self.row(id).await?.ok_or(SealProblem::Missing)?;
        let seals = self.inner.store.seals();
        let old = seals.key(id).ok_or(SealProblem::Locked)?;
        let (envelope, unlocked) = with.new_key(id)?;
        let folders = self.inner.folders.clone();
        // Open data are newer than their archive; a new profile has neither.
        let known = if folders.path(id).exists() {
            0
        } else {
            files::to_open(&folders, id, row.generation, old.key.id)?
        };
        let written = match known {
            0 => {
                let next = files::next(&folders, id, row.generation);
                let (envelope, unlocked) = (envelope.clone(), Arc::clone(&unlocked));
                self.pack(id, next, envelope, unlocked, hears).await?
            }
            known => {
                let settings = seals.settings(id).await;
                let settings = settings.map_err(|error| of_store(id, &error))?;
                let (envelope, new) = (envelope.clone(), Arc::clone(&unlocked));
                let now = self.inner.clock.now_ms();
                blocking(move || {
                    let contents = Contents {
                        envelope,
                        generation: files::next(&folders, id, known),
                        now,
                        settings: &settings,
                        is_left_out: &|_| false,
                    };
                    let mut hears = |done, whole| hears(done, whole);
                    let old = (known, &old.key);
                    files::change_key(&folders, id, old, &new.key, &contents, &mut hears)
                })
                .await?
            }
        };
        self.takes_over(id, envelope, unlocked, written).await
    }

    async fn takes_over(
        &self,
        id: ProfileId,
        envelope: Envelope,
        unlocked: Arc<Unlocked>,
        written: Written,
    ) -> Result<(), SealProblem> {
        let seals = self.inner.store.seals();
        let given = seals.give_key(id, envelope, unlocked, written);
        given.await.map_err(|error| of_store(id, &error))?;
        if let Err(problem) = self.clear_up(id, vec![written.generation]).await {
            // It has the password, and whoever has asked closes it next: that tries again.
            tracing::warn!(profile = %id, ?problem, "open data stay beside a sealed profile");
        }
        Ok(())
    }

    /// Whether this password opens every one of the profiles. Being unlocked is not enough to
    /// take a password away: somebody else may have sat down at the computer.
    pub async fn fits(
        &self,
        ids: &[ProfileId],
        password: Zeroizing<String>,
    ) -> Result<bool, CoreError> {
        let (seals, password) = (self.inner.store.seals(), Arc::new(password));
        let mut keys: HashMap<Vec<u8>, Key> = HashMap::new();
        for id in ids {
            let Some(row) = seals.get(*id).await? else {
                continue;
            };
            let effort = row.envelope.effort;
            let salt = effort.salt.to_vec();
            if !keys.contains_key(&salt) {
                keys.insert(salt.clone(), Self::key_of(effort, &password).await?);
            }
            if row.envelope.open(&keys[&salt]).is_err() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Takes the password away: the data lie in the open from now on.
    pub async fn take(&self, id: ProfileId, hears: Hears) -> Result<(), LaunchProblem> {
        let opened = self.open(id, hears).await;
        opened.map_err(LaunchProblem::NotOpened)?;
        let _turn = self.turn(id).await.map_err(LaunchProblem::NotOpened)?;
        // From here on the folder is all there is of the data.
        let folders = self.inner.folders.clone();
        let flushed = blocking(move || files::flush_open(&folders, id)).await;
        flushed.map_err(LaunchProblem::NotOpened)?;
        let taken = self.inner.store.seals().take_key(id).await;
        taken.map_err(|error| match error {
            // While a profile is locked nobody knows that it needs the proxy.
            StoreError::RouteNotFound(_) => LaunchProblem::NoRoute,
            error => LaunchProblem::NotOpened(of_store(id, &error)),
        })?;
        self.touched(id);
        let folders = self.inner.folders.clone();
        let dropped = blocking(move || {
            files::drop_archives(&folders, id);
            Ok(())
        });
        dropped.await.map_err(LaunchProblem::NotOpened)
    }

    /// Puts in order what the last run of the program has left; everybody else waits for that.
    /// Answers with the profiles that lie open and can be sealed now.
    pub async fn left_open(&self) -> &[ProfileId] {
        self.inner
            .left_open
            .get_or_init(|| self.put_in_order())
            .await
    }

    /// Whether some profiles have turned out to have a password.
    pub fn has_learnt(&self) -> bool {
        self.inner.has_learnt.load(Ordering::Acquire)
    }

    async fn put_in_order(&self) -> Vec<ProfileId> {
        let mut left_open = Vec::new();
        let rows = match self.inner.store.seals().list().await {
            Ok(rows) => rows,
            Err(error) => {
                tracing::error!(%error, "what the last start has left stays as it is");
                return left_open;
            }
        };
        let keys = rows.iter().map(|row| (row.profile_id, row.envelope.key_id));
        let keys: HashMap<ProfileId, KeyId> = keys.collect();
        for id in self.inner.folders.with_archives() {
            if let Err(problem) = self.learn(id, keys.get(&id).copied()).await {
                tracing::error!(profile = %id, ?problem, "nobody knows whose the archives are");
            }
        }
        for row in rows {
            let id = row.profile_id;
            match self.put_one_in_order(&row).await {
                Ok(true) => left_open.push(id),
                Ok(false) => {}
                // The others have nothing to do with it.
                Err(error) => {
                    tracing::error!(profile = %id, %error, "what the last start has left stays");
                }
            }
        }
        left_open
    }

    /// A database that was a copy may be older than the archives of a profile, and then it has never
    /// heard of their password. It learns of it from the newest one. `known`: the key it has.
    async fn learn(&self, id: ProfileId, known: Option<KeyId>) -> Result<bool, SealProblem> {
        let folders = self.inner.folders.clone();
        let unknown = blocking(move || files::unknown(&folders, id, known)).await?;
        let Some((header, archive_bytes)) = unknown else {
            return Ok(false);
        };
        let written = Written {
            generation: header.generation,
            archive_bytes,
            open_bytes: archive_bytes,
        };
        let seals = self.inner.store.seals();
        let learnt = seals.learn(id, header.envelope, written, header.sealed_at);
        learnt.await.map_err(|error| of_store(id, &error))?;
        tracing::warn!(profile = %id, "the database learns of a password from the archive");
        self.inner.has_learnt.store(true, Ordering::Release);
        Ok(true)
    }

    /// Whether the data of the profile lie open and can be sealed now.
    async fn put_one_in_order(&self, row: &SealRow) -> Result<bool, StoreError> {
        let (seals, id) = (self.inner.store.seals(), row.profile_id);
        let is_running = self.inner.running.contains(&id);
        let is_there = self.inner.folders.path(id).exists();
        if !row.is_open || !is_there && !is_running {
            // Either nothing was unpacked, or all of it is in the archive already.
            if row.is_open {
                seals.stays_sealed(id).await?;
            }
            // A database older than the files must not throw away the only data there are.
            // What does not go now is taken away once more, before the eyes of the person.
            return Ok(self.tidy(row).await.is_err());
        }
        locked(&self.inner.survivors).insert(id);
        // Nobody has given the password in this run: its key goes when the data are sealed.
        let key = seals.left_key(id, self.inner.vault.key().await?).await?;
        let Some(key) = key.filter(|key| key.id == row.envelope.key_id) else {
            return Ok(false);
        };
        seals.unlock(id, Arc::new(Unlocked::new(key, None)?));
        locked(&self.inner.leaving).insert(id);
        Ok(!is_running)
    }
}

/// A key made of a new password.
pub(crate) struct Lockable {
    effort: Effort,
    key: Arc<Key>,
}

impl Lockable {
    /// A key for a file that is no profile.
    pub fn for_file(&self) -> Result<(Envelope, DataKey), StoreError> {
        let key = DataKey::random()?;
        Ok((Envelope::new(self.effort, &self.key, &key)?, key))
    }

    /// Every profile has a key of its own, whatever its password is.
    fn new_key(&self, id: ProfileId) -> Result<(Envelope, Arc<Unlocked>), SealProblem> {
        let made = DataKey::random().map_err(StoreError::from).and_then(|key| {
            let envelope = Envelope::new(self.effort, &self.key, &key)?;
            let unlocked = Unlocked::new(key, Some(Arc::clone(&self.key)))?;
            Ok((envelope, Arc::new(unlocked)))
        });
        made.map_err(|error| of_store(id, &error))
    }
}
