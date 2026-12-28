//! Profiles with a password (09 §7, §9, §10): given, taken, changed and asked for, and what a
//! crash of the program leaves behind.

pub(crate) mod files;
#[cfg(all(test, feature = "test-support"))]
mod tests;

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use hp_crypto::envelope::{DataKey, Envelope};
use hp_crypto::folder::FolderProblem;
use hp_crypto::password::Effort;
use hp_crypto::{CryptoError, Key};
use hp_domain::profile::{ProfileCard, ProfileKind};
use hp_domain::session::{LaunchProblem, SealProblem};
use hp_domain::{Clock, ErrorCode, HasErrorCode as _, ProfileId};
use hp_platform::sync::lock as locked;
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
    /// What the last run has left has been put in order.
    left: OnceCell<Left>,
    has_learnt: AtomicBool,
}

/// The profiles whose data the last run has left in the open.
#[derive(Default)]
struct Left {
    /// These can be sealed now.
    open: Vec<ProfileId>,
    /// These wait for their password.
    waiting: Vec<ProfileId>,
}

/// How the last run has left one profile.
enum Found {
    InOrder,
    Open,
    Waiting,
}

/// What has come of a password.
#[derive(Debug)]
pub(crate) struct Opened {
    /// The profiles that are open now.
    pub open: Vec<ProfileId>,
    /// These stay locked, though the password is theirs.
    pub failed: Vec<(ProfileId, SealProblem)>,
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

fn of_store(id: ProfileId, error: &StoreError) -> SealProblem {
    if matches!(error, StoreError::Locked(_)) {
        return SealProblem::Locked;
    }
    tracing::error!(profile = %id, %error, "the database does not take a sealed profile");
    if error.code() == ErrorCode::DiskFull {
        return SealProblem::NoRoom;
    }
    SealProblem::Disk
}

/// [`files::blocking`], told as a problem of a sealed profile.
async fn blocking<T, E>(
    work: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<T, SealProblem>
where
    T: Send + 'static,
    E: From<io::Error> + Into<FolderProblem> + Send + 'static,
{
    files::blocking(work).await.map_err(files::told)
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
                left: OnceCell::new(),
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
    pub async fn bring_in(&self, id: ProfileId) -> Result<(), SealProblem> {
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
    /// them.
    pub async fn unlock(
        &self,
        ids: &[ProfileId],
        password: Zeroizing<String>,
    ) -> Result<Opened, CoreError> {
        self.left().await;
        let (seals, password) = (self.inner.store.seals(), Arc::new(password));
        let all = seals.list().await?;
        let mut keys: HashMap<Vec<u8>, Arc<Key>> = HashMap::new();
        // One that is to be locked has to hear its password again.
        let is_open = |id| seals.key(id).is_some() && !self.is_leaving(id);
        let wanted = all.iter().filter(|row| ids.contains(&row.profile_id));
        for row in wanted.filter(|row| !is_open(row.profile_id)) {
            let effort = row.envelope.effort;
            // The same salt means the same key, and a second of waiting less.
            if let std::collections::hash_map::Entry::Vacant(entry) =
                keys.entry(effort.salt.to_vec())
            {
                entry.insert(Arc::new(Self::key_of(effort, &password).await?));
            }
        }
        let (mut open, mut failed) = (Vec::new(), Vec::new());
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
                        failed.push((id, problem));
                        continue;
                    }
                    seals.unlock(id, key);
                    open.push(id);
                }
                Err(CryptoError::DoesNotOpen) => {}
                Err(error) => return Err(StoreError::from(error).into()),
            }
        }
        locked(&self.inner.leaving).retain(|id| !open.contains(id));
        for id in ids.iter().filter(|id| is_open(**id)) {
            if !open.contains(id) {
                open.push(*id);
            }
        }
        Ok(Opened { open, failed })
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
        self.left().await;
        let turn = self.turn(id).await?;
        let Some(row) = self.row(id).await? else {
            // The start may have met something that held the archives.
            let is_sealed = self.learn(id).await?;
            return if is_sealed {
                Err(SealProblem::Locked)
            } else {
                Ok(())
            };
        };
        let seals = self.inner.store.seals();
        let unlocked = seals.key(id).ok_or(SealProblem::Locked)?;
        let folders = self.inner.folders.clone();
        let is_there = self.is_unpacked(&row).await?;
        self.opens(id).await?;
        if is_there {
            return Ok(());
        }
        let is_disposable = self.is_disposable(id).await?;
        let _slot = self.inner.slots.acquire().await;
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

    /// From now on what lies in the folder of the profile counts, and not its archive.
    async fn opens(&self, id: ProfileId) -> Result<(), SealProblem> {
        // Without the key of the secrets the profile opens all the same. Only a crash is worse
        // then: somebody has to give the password before it is sealed again.
        let vault = self.inner.vault.key().await;
        let vault = vault.inspect_err(|error| tracing::warn!(%error, "no key for a crash"));
        let opens = self.inner.store.seals().opens(id, vault.ok()).await;
        opens.map_err(|error| of_store(id, &error))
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

    /// After the browser has ended: seals what lies in the open. On failure the data stay where they
    /// are, and the next closing or the next start seals them. `false`: there was nothing to do.
    pub async fn close(&self, id: ProfileId, hears: Hears) -> Result<bool, SealProblem> {
        self.left().await;
        let _turn = self.turn(id).await?;
        let Some(row) = self.row(id).await? else {
            return Ok(false);
        };
        let has_closed = self.close_newest(&row, Arc::clone(&hears)).await?;
        Ok(self.seal_forgotten(&row, hears).await? || has_closed)
    }

    /// Seals what the browser has left.
    async fn close_newest(&self, row: &SealRow, hears: Hears) -> Result<bool, SealProblem> {
        let id = row.profile_id;
        if !row.is_open {
            if !self.inner.folders.lies_open(id) {
                return Ok(false);
            }
            // Another program has held the open data when they were sealed.
            if self.tidy(row).await? {
                return Ok(true);
            }
        }
        let seals = self.inner.store.seals();
        let is_fresh = locked(&self.inner.fresh).remove(&id);
        let is_kept = !is_fresh && !self.is_disposable(id).await?;
        if !is_kept || !self.inner.folders.path(id).exists() {
            // The browser has not started after all, the profile leaves nothing behind, or somebody
            // has deleted its data. An empty archive must not take the place of the one that has
            // them.
            let folders = self.inner.folders.clone();
            blocking(move || files::drop_open(&folders, id)).await?;
            self.stays_sealed(id).await;
            return Ok(true);
        }
        let unlocked = seals.key(id).ok_or(SealProblem::Locked)?;
        let _slot = self.inner.slots.acquire().await;
        let next = files::next(&self.inner.folders, id, row.generation);
        let (folders, envelope) = (&self.inner.folders, row.envelope.clone());
        let written = self.pack(folders, id, next, envelope, Arc::clone(&unlocked), hears);
        let written = written.await?;
        let sealed = seals.sealed(id, written).await;
        sealed.map_err(|error| of_store(id, &error))?;
        let mut kept = vec![written.generation];
        if locked(&self.inner.survivors).remove(&id) {
            kept.extend(files::own(&self.inner.folders, id, unlocked.key.id));
        }
        self.closes(id, kept).await.map(|()| true)
    }

    /// The data have just got into these archives. What does not leave its place counts on: whoever
    /// keeps it there, a program with a document from the browser, may still write to it.
    async fn closes(&self, id: ProfileId, archives: Vec<u64>) -> Result<(), SealProblem> {
        let cleared = self.clear_up(id, archives).await;
        if cleared.is_err() && self.inner.folders.path(id).exists() {
            self.opens(id).await?;
        }
        cleared
    }

    /// The password covers what was put aside when the profile came back in a file as well. It gets
    /// archives of its own, where it lies.
    async fn seal_forgotten(&self, row: &SealRow, hears: Hears) -> Result<bool, SealProblem> {
        let id = row.profile_id;
        let mut has_found = false;
        for there in self.inner.folders.forgotten(id) {
            if !there.lies_open(id) {
                continue;
            }
            if there.path(id).exists() {
                let unlocked = self.inner.store.seals().key(id);
                let unlocked = unlocked.ok_or(SealProblem::Locked)?;
                let _slot = self.inner.slots.acquire().await;
                let (next, envelope) = (files::next(&there, id, 0), row.envelope.clone());
                let hears = Arc::clone(&hears);
                self.pack(&there, id, next, envelope, unlocked, hears)
                    .await?;
            }
            blocking(move || files::drop_open(&there, id)).await?;
            has_found = true;
        }
        Ok(has_found)
    }

    async fn pack(
        &self,
        folders: &ProfileFolders,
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
        let (folders, now) = (folders.clone(), self.inner.clock.now_ms());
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

    /// Takes away what a sealed profile does not need. `false`: its data still lie in the open, for
    /// the archive the database knows of is not there, and they may be the only ones.
    async fn tidy(&self, row: &SealRow) -> Result<bool, SealProblem> {
        let id = row.profile_id;
        let own = files::own(&self.inner.folders, id, row.envelope.key_id);
        if own.first() == Some(&row.generation) || self.is_disposable(id).await? {
            return self.clear_up(id, own).await.map(|()| true);
        }
        let folders = self.inner.folders.clone();
        blocking(move || files::drop_half(&folders, id).map(|()| !folders.path(id).exists())).await
    }

    /// Whether the newest data of the profile lie in its folder. One the database does not speak of
    /// goes first: a browser nobody follows may have left something there after they were sealed.
    async fn is_unpacked(&self, row: &SealRow) -> Result<bool, SealProblem> {
        let is_there = self.inner.folders.path(row.profile_id).exists();
        if row.is_open || !is_there {
            return Ok(is_there);
        }
        Ok(!self.tidy(row).await?)
    }

    /// Whether something of the profile is in the open, even if the database knows better.
    pub fn lies_open(&self, row: &SealRow) -> bool {
        row.is_open || self.inner.folders.lies_open(row.profile_id)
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
        self.left().await;
        let _turn = self.turn(id).await?;
        if self.row(id).await?.is_some() {
            // Its data are in an archive, and an empty one must not take the place of that.
            return Ok(());
        }
        if self.learn(id).await? {
            // It has one already: the start has met something that held the archives.
            return Err(SealProblem::Locked);
        }
        let _slot = self.inner.slots.acquire().await;
        let (envelope, unlocked) = with.new_key(id)?;
        let spared = files::spare(&self.inner.folders, id, self.inner.clock.now_ms());
        spared.map_err(files::told)?;
        let generation = files::next(&self.inner.folders, id, 0);
        let packed = self.pack(
            &self.inner.folders,
            id,
            generation,
            envelope.clone(),
            Arc::clone(&unlocked),
            hears,
        );
        let written = packed.await?;
        let given = self.takes_over(id, envelope, unlocked, written).await;
        if given.is_err() && matches!(self.row(id).await, Ok(None)) {
            let folders = self.inner.folders.clone();
            // Whatever stays opens with the password the person has just given.
            let _ = blocking(move || files::drop_archives(&folders, id)).await;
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
        self.left().await;
        let _turn = self.turn(id).await?;
        let _slot = self.inner.slots.acquire().await;
        let row = self.row(id).await?.ok_or(SealProblem::Missing)?;
        let seals = self.inner.store.seals();
        let old = seals.key(id).ok_or(SealProblem::Locked)?;
        let (envelope, unlocked) = with.new_key(id)?;
        let folders = self.inner.folders.clone();
        // Open data are newer than their archive; a new profile has neither.
        let known = if self.is_unpacked(&row).await? {
            0
        } else {
            files::to_open(&folders, id, row.generation, old.key.id).map_err(files::told)?
        };
        let written = match known {
            0 => {
                let next = files::next(&folders, id, row.generation);
                let (envelope, unlocked) = (envelope.clone(), Arc::clone(&unlocked));
                self.pack(&folders, id, next, envelope, unlocked, hears)
                    .await?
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
        if let Err(problem) = self.closes(id, vec![written.generation]).await {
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
        let store = &self.inner.store;
        let route = self.card(id).await.map_err(LaunchProblem::NotOpened)?;
        let route = store.routes().get(route.route_id).await;
        if matches!(route, Err(StoreError::RouteNotFound(_))) {
            // While a profile is locked nobody knows that it needs the proxy.
            return Err(LaunchProblem::NoRoute);
        }
        let folders = self.inner.folders.clone();
        let flushed = blocking(move || files::flush_open(&folders, id)).await;
        flushed.map_err(LaunchProblem::NotOpened)?;
        // From here on the folder is all there is of the data. The profile has its password until
        // the last archive is gone, so whatever comes in between seals it again.
        self.touched(id);
        let folders = self.inner.folders.clone();
        let dropped = blocking(move || files::drop_archives(&folders, id)).await;
        dropped.map_err(LaunchProblem::NotOpened)?;
        let taken = store.seals().take_key(id).await;
        taken.map_err(|error| LaunchProblem::NotOpened(of_store(id, &error)))
    }

    /// Puts in order what the last run of the program has left; everybody else waits for that.
    async fn left(&self) -> &Left {
        let put_in_order = || self.put_in_order();
        self.inner.left.get_or_init(put_in_order).await
    }

    /// The profiles that lie open since the last run and can be sealed now.
    pub async fn left_open(&self) -> &[ProfileId] {
        &self.left().await.open
    }

    /// The profiles that lie open since the last run until somebody gives their password.
    pub async fn left_waiting(&self) -> &[ProfileId] {
        &self.left().await.waiting
    }

    /// Whether some profiles have turned out to have a password.
    pub fn has_learnt(&self) -> bool {
        self.inner.has_learnt.load(Ordering::Acquire)
    }

    async fn put_in_order(&self) -> Left {
        for id in self.inner.folders.with_archives() {
            if let Err(problem) = self.learn(id).await {
                tracing::error!(profile = %id, ?problem, "nobody knows whose the archives are");
            }
        }
        let rows = self.inner.store.seals().list().await;
        let rows = rows.unwrap_or_else(|error| {
            tracing::error!(%error, "what the last start has left stays as it is");
            Vec::new()
        });
        let mut left = Left::default();
        for row in rows {
            let id = row.profile_id;
            match self.put_one_in_order(&row).await {
                Ok(Found::Open) => left.open.push(id),
                Ok(Found::Waiting) => left.waiting.push(id),
                Ok(Found::InOrder) => {}
                // The others have nothing to do with it.
                Err(error) => {
                    tracing::error!(profile = %id, %error, "what the last start has left stays");
                }
            }
        }
        left
    }

    /// A database that was a copy may be older than the archives of a profile, and then it has never
    /// heard of their password. It learns of it from the newest one.
    async fn learn(&self, id: ProfileId) -> Result<bool, SealProblem> {
        let known = self.row(id).await?.map(|row| row.envelope.key_id);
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

    async fn put_one_in_order(&self, row: &SealRow) -> Result<Found, StoreError> {
        let (seals, id) = (self.inner.store.seals(), row.profile_id);
        let is_running = self.inner.running.contains(&id);
        let is_there = self.inner.folders.path(id).exists();
        if !row.is_open || !is_there && !is_running {
            // Either nothing was unpacked, or all of it is in the archive already.
            if row.is_open {
                seals.stays_sealed(id).await?;
            }
            match self.tidy(row).await {
                // What was put aside once waits for the password.
                Ok(true) if self.inner.folders.lies_open(id) => return Ok(Found::Waiting),
                Ok(true) => return Ok(Found::InOrder),
                Ok(false) => {}
                // What does not go now is taken away once more, before the eyes of the person.
                Err(_) => return Ok(Found::Open),
            }
        }
        locked(&self.inner.survivors).insert(id);
        let key = self.left_key(row).await.unwrap_or_else(|error| {
            tracing::error!(profile = %id, %error, "nobody knows the key of open data");
            None
        });
        // Whoever works with the browser hears of a missing password when it closes.
        let Some(key) = key else {
            return Ok(if is_running {
                Found::InOrder
            } else {
                Found::Waiting
            });
        };
        // Nobody has given the password in this run: its key goes when the data are sealed.
        seals.unlock(id, Arc::new(Unlocked::new(key, None)?));
        locked(&self.inner.leaving).insert(id);
        Ok(if is_running {
            Found::InOrder
        } else {
            Found::Open
        })
    }

    /// The key a crash has left for the open data of the profile.
    async fn left_key(&self, row: &SealRow) -> Result<Option<DataKey>, StoreError> {
        let (seals, vault) = (self.inner.store.seals(), self.inner.vault.key().await?);
        let key = seals.left_key(row.profile_id, vault).await?;
        Ok(key.filter(|key| key.id == row.envelope.key_id))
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
