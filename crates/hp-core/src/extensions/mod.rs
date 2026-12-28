//! The library of extensions: added by hand, brought up to date by itself (05 §7, §10), and
//! handed to the profiles that want them.

mod ready;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hp_domain::command::Caller;
use hp_domain::command::extensions::{
    ExtensionAcceptUpdate, ExtensionListOutput, ExtensionSetCreate, ExtensionSetUpdate,
    ExtensionUpdates, ProfileExtensions,
};
use hp_domain::command::profiles::ProfilesOutput;
use hp_domain::event::CoreEvent;
use hp_domain::extension::{
    Description, ExtensionCard, ExtensionSet, Family, Origin, PackageProblem, Waiting,
    compare_versions,
};
use hp_domain::identity::{Os, OsFamily, user_agent};
use hp_domain::profile::{EngineId, ProfileCard};
use hp_domain::subscription::FetchProblem;
use hp_domain::{Clock, ExtensionId, ExtensionSetId};
use hp_engines::{Packages, WayOut, load};
use hp_extensions::catalogue::{Catalogue, Package};
use hp_extensions::store::{Newer, Stores, Wanted, read_chrome_versions, read_mozilla};
use hp_extensions::{Asked, Files, Installed, Prepared, UNPACKED, XPI, is_picture, prepare};
use hp_platform::digits;
use hp_store::{Store, Stored, Version};
use sha2::{Digest as _, Sha256};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::again::again;
use crate::error::CoreError;
use crate::events::Events;

const LARGEST: usize = 128 << 20;
const LONGEST_ANSWER: usize = 4 << 20;
/// A profile that is just opening may still be taking its copies.
const KEPT_FOR: Duration = Duration::from_mins(1);
const FIRST_LOOK_IN: Duration = Duration::from_mins(2);
const LOOK_EVERY: Duration = Duration::from_hours(12);
/// The Chrome Web Store is asked about this many at once.
const TOGETHER: usize = 20;

/// Where extensions come from, besides files.
pub(crate) struct Sources {
    stores: Stores,
    catalogue: Catalogue,
}

impl Sources {
    pub fn new(stores: Stores, catalogue: &str) -> Result<Self, CoreError> {
        let catalogue = Catalogue::parse(catalogue).map_err(CoreError::Catalogue)?;
        Ok(Self { stores, catalogue })
    }
}

struct Inner {
    store: Store,
    packages: Packages,
    way_out: Arc<dyn WayOut>,
    clock: Arc<dyn Clock>,
    events: Events,
    sources: Sources,
    /// With a folder for each version.
    root: PathBuf,
    /// Whoever changes the library does it alone, and nobody waits for a store meanwhile.
    turn: Mutex<()>,
    /// Newer versions are looked for once at a time.
    look: Mutex<()>,
    is_checking: AtomicBool,
}

/// A cheap handle; clones share one state.
#[derive(Clone)]
pub(crate) struct ExtensionsService {
    inner: Arc<Inner>,
}

/// What one look for newer versions has come to.
#[derive(Default)]
struct Round {
    updated: usize,
    /// A store did not answer.
    unreachable: Option<PackageProblem>,
}

/// A newer version, and where it is.
enum Next {
    InStore(Newer),
    Released(Package),
}

impl Next {
    fn version(&self) -> &str {
        match self {
            Self::InStore(newer) => &newer.version,
            Self::Released(package) => &package.version,
        }
    }
}

/// The page tells that newer versions are being looked for, for as long as this lives.
struct Checking<'a>(&'a ExtensionsService);

impl<'a> Checking<'a> {
    fn begin(service: &'a ExtensionsService) -> Self {
        service.inner.is_checking.store(true, Ordering::Relaxed);
        service.tell();
        Self(service)
    }
}

impl Drop for Checking<'_> {
    fn drop(&mut self) {
        self.0.inner.is_checking.store(false, Ordering::Relaxed);
        self.0.tell();
    }
}

fn to_package(problem: FetchProblem) -> PackageProblem {
    match problem {
        FetchProblem::Proxy => PackageProblem::Proxy,
        // A store keeps what its author or the law has taken away behind these. Any other
        // refusal is a trouble of the store itself.
        FetchProblem::Refused {
            status: 401 | 403 | 404 | 410 | 451,
        } => PackageProblem::NotFound,
        FetchProblem::TooLarge => PackageProblem::TooLarge,
        _ => PackageProblem::Network,
    }
}

fn version_in(folder: Uuid, prepared: Prepared) -> Version {
    Version {
        folder,
        description: prepared.description,
        size: prepared.size,
        icon: prepared.icon,
    }
}

/// `expected`: SHA-256 in hexadecimal digits.
fn is_hash(expected: &str, content: &[u8]) -> bool {
    let hash = Sha256::digest(content);
    expected.eq_ignore_ascii_case(&digits::hex(&hash))
}

impl ExtensionsService {
    pub fn new(
        store: Store,
        packages: Packages,
        way_out: Arc<dyn WayOut>,
        clock: Arc<dyn Clock>,
        events: Events,
        sources: Sources,
        root: PathBuf,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                store,
                packages,
                way_out,
                clock,
                events,
                sources,
                root,
                turn: Mutex::default(),
                look: Mutex::default(),
                is_checking: AtomicBool::new(false),
            }),
        }
    }

    /// Looks for newer versions from time to time, and takes away what a crash has left.
    pub fn keep_fresh(&self) {
        let (this, clock) = (self.clone(), Arc::clone(&self.inner.clock));
        // Those of now: whatever somebody brings later is known only when it is ready.
        let versions = versions_in(&self.inner.root);
        tokio::spawn(async move {
            this.tidy(versions).await;
            let look = || async {
                let looked = this.check_updates().await;
                let looked = looked.inspect_err(|error| {
                    tracing::warn!(%error, "extensions were not brought up to date");
                });
                looked.is_ok()
            };
            again(clock, FIRST_LOOK_IN, LOOK_EVERY, look).await;
        });
    }

    pub fn tell(&self) {
        self.inner.events.tell(CoreEvent::ExtensionsChanged);
    }

    pub fn folder(&self, version: Uuid) -> PathBuf {
        self.inner.root.join(version.to_string())
    }

    pub async fn list(&self) -> Result<ExtensionListOutput, CoreError> {
        let stored = self.inner.store.extensions().list().await?;
        Ok(ExtensionListOutput {
            extensions: stored.into_iter().map(|one| self.shown(one)).collect(),
            sets: self.inner.store.extensions().sets().await?,
            is_checking: self.inner.is_checking.load(Ordering::Relaxed),
        })
    }

    /// With the whole way to its picture, and whether its files are there at all: a copy of the
    /// database may name some that were deleted since.
    fn shown(&self, stored: Stored) -> ExtensionCard {
        let folder = self.folder(stored.folder);
        let mut card = stored.card;
        if !folder.exists() {
            card.problem = Some(PackageProblem::Unreadable);
        }
        let icon = card.icon.take().map(|icon| folder.join(icon));
        let icon = icon.filter(|icon| is_picture(icon));
        card.icon = icon.map(|icon| icon.display().to_string());
        card
    }

    /// Nothing is kept of what does not get into the library.
    pub async fn add(&self, source: &str, caller: &Caller) -> Result<ExtensionCard, CoreError> {
        let wanted = Wanted::read(source).ok_or(PackageProblem::Unclear)?;
        self.add_wanted(wanted, caller).await
    }

    async fn add_wanted(
        &self,
        wanted: Wanted,
        caller: &Caller,
    ) -> Result<ExtensionCard, CoreError> {
        let (files, asked, origin) = match wanted {
            Wanted::Chrome(id) => {
                let browser_id = id.to_string();
                if let Some(twin) = self.twin(&browser_id).await? {
                    return Ok(twin);
                }
                let stores = &self.inner.sources.stores;
                let address = stores.chrome_package(id, &self.chromium());
                let asked = Asked {
                    family: Some(Family::Chromium),
                    browser_id: Some(browser_id),
                    is_signed_by_store: true,
                    ..Asked::default()
                };
                let package = self.package(&address, None).await?;
                (Files::Package(package), asked, Origin::ChromeStore)
            }
            Wanted::Mozilla(name) => {
                let addon = self.addon(&name).await?;
                let newest = addon.newest;
                let package = self.package(&newest.address, Some(&newest.sha256)).await?;
                let asked = Asked {
                    family: Some(Family::Firefox),
                    browser_id: Some(addon.gecko_id),
                    version: Some(newest.version),
                    is_vouched_for: true,
                    ..Asked::default()
                };
                let origin = Origin::Mozilla { slug: addon.slug };
                (Files::Package(package), asked, origin)
            }
            Wanted::Path(path) if path.is_dir() => {
                (Files::Folder(path), Asked::default(), Origin::File)
            }
            Wanted::Path(path) => {
                let is_small = path
                    .metadata()
                    .is_ok_and(|file| file.len() <= LARGEST as u64);
                if !is_small {
                    return Err(PackageProblem::TooLarge.into());
                }
                let package = tokio::fs::read(path).await;
                let package = package.map_err(|_| PackageProblem::Unreadable)?;
                (Files::Package(package), Asked::default(), Origin::File)
            }
        };
        let (folder, prepared) = self.prepare(files, asked).await?;
        // A file from the store is as good as the store itself.
        let origin = if prepared.is_from_store {
            Origin::ChromeStore
        } else {
            origin
        };
        self.keep((folder, prepared), origin, caller).await
    }

    /// Puts a version into the library, in the place of the one that is there.
    async fn keep(
        &self,
        (folder, prepared): (Uuid, Prepared),
        origin: Origin,
        caller: &Caller,
    ) -> Result<ExtensionCard, CoreError> {
        let _turn = self.inner.turn.lock().await;
        let library = self.inner.store.extensions().list().await?;
        let is_same = |known: &Stored| {
            let (one, other) = (&known.card.description, &prepared.description);
            (one.family, &one.browser_id) == (other.family, &other.browser_id)
        };
        let is_file = |known: &Stored| known.card.origin == Origin::File;
        // There may be more of them, which have come with profiles.
        let known = library.into_iter().filter(is_same).min_by_key(is_file);
        let gives_way = |known: &Stored| is_file(known) && !matches!(caller, Caller::Mcp { .. });
        if origin == Origin::File && !known.as_ref().is_none_or(gives_way) {
            self.throw_away(folder);
            return Err(PackageProblem::Known.into());
        }
        let version = version_in(folder, prepared);
        let new = match &known {
            Some(known) => {
                let mut new = known.clone();
                if origin != Origin::File && is_file(known) {
                    // Until now there may have been anything under this name.
                    self.replace(&mut new, version);
                } else {
                    self.renew(&mut new, version);
                }
                new.card.origin = origin;
                new
            }
            None => self.one_more(version, origin),
        };
        self.put(new.clone(), known).await?;
        Ok(self.shown(new))
    }

    fn one_more(&self, version: Version, origin: Origin) -> Stored {
        let now = self.inner.clock.now_ms();
        Stored {
            card: ExtensionCard {
                id: ExtensionId::new(),
                description: version.description,
                origin,
                added_at: now,
                updated_at: now,
                size: version.size,
                icon: version.icon,
                waiting: None,
                problem: None,
            },
            folder: version.folder,
            waiting: None,
        }
    }

    /// An extension that has come with profiles from another computer; its files lie in the
    /// folder `from`. The file may come from anybody, so what the extension says of itself is read
    /// anew, it is one more in the library whatever it was called there, and no store is told to
    /// have sent it.
    pub async fn take_in(&self, told: &Description, from: &Path) -> Result<Stored, PackageProblem> {
        let files = match told.family {
            Family::Chromium => Files::Folder(from.join(UNPACKED)),
            Family::Firefox => {
                let package = tokio::fs::read(from.join(XPI)).await;
                Files::Package(package.map_err(|_| PackageProblem::Unreadable)?)
            }
        };
        let asked = Asked {
            family: Some(told.family),
            browser_id: Some(told.browser_id.clone()),
            ..Asked::default()
        };
        let (folder, prepared) = self.prepare(files, asked).await?;
        Ok(self.one_more(version_in(folder, prepared), Origin::File))
    }

    /// Writes the new version down and forgets the files of the `old` one.
    async fn put(&self, new: Stored, old: Option<Stored>) -> Result<(), CoreError> {
        self.inner.store.extensions().put(new.clone()).await?;
        if let Some(old) = old {
            let folders = [Some(old.folder), old.waiting.map(|version| version.folder)];
            let kept = [Some(new.folder), new.waiting.map(|version| version.folder)];
            for folder in folders.into_iter().flatten() {
                if !kept.contains(&Some(folder)) {
                    self.throw_away(folder);
                }
            }
        }
        self.tell();
        Ok(())
    }

    /// Deletes the files of a version a little later, unless somebody still needs them: whoever
    /// puts an older copy of the database back finds them there.
    pub fn throw_away(&self, version: Uuid) {
        let (folder, extensions) = (self.folder(version), self.inner.store.extensions());
        tokio::spawn(async move {
            tokio::time::sleep(KEPT_FOR).await;
            // The next start of the program tries once more.
            if extensions
                .folders()
                .await
                .is_ok_and(|needed| !needed.contains(&version))
                && let Err(error) = tokio::fs::remove_dir_all(folder).await
            {
                tracing::info!(%error, "an old version of an extension stays for now");
            }
        });
    }

    async fn prepare(
        &self,
        files: Files,
        asked: Asked,
    ) -> Result<(Uuid, Prepared), PackageProblem> {
        let version = Uuid::new_v4();
        let folder = self.folder(version);
        let prepared = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&folder).map_err(|_| PackageProblem::Disk)?;
            prepare(&files, &asked, &folder)
        });
        let prepared = prepared.await.unwrap_or_else(|error| {
            tracing::error!(%error, "an extension was not prepared");
            Err(PackageProblem::Broken)
        });
        match prepared {
            Ok(prepared) => Ok((version, prepared)),
            Err(problem) => {
                self.throw_away(version);
                Err(problem)
            }
        }
    }

    /// The version of Chromium the store gives packages for: that of the newest browser.
    fn chromium(&self) -> String {
        let index = self.inner.packages.index();
        let newest = index.recommended(&EngineId::ALIASMODE);
        newest.map_or_else(
            || "159.0.0.0".to_owned(),
            |entry| entry.browser_version.clone(),
        )
    }

    /// The stores are to see a browser, not a program for many profiles.
    fn agent(&self) -> String {
        let windows = Os {
            family: OsFamily::Windows,
            version: String::new(),
        };
        user_agent(None, &windows, &EngineId::ALIASMODE, &self.chromium())
    }

    async fn package(
        &self,
        address: &str,
        sha256: Option<&str>,
    ) -> Result<Vec<u8>, PackageProblem> {
        let loaded = load(&*self.inner.way_out, address, &self.agent(), LARGEST).await;
        let loaded = loaded.map_err(to_package)?;
        if loaded.body.is_empty() || !self.inner.sources.stores.send_from(&loaded.address) {
            return Err(PackageProblem::NotFound);
        }
        if sha256.is_some_and(|expected| !is_hash(expected, &loaded.body)) {
            return Err(PackageProblem::Signature);
        }
        Ok(loaded.body)
    }

    async fn answer(&self, address: &str) -> Result<String, PackageProblem> {
        let loaded = load(&*self.inner.way_out, address, &self.agent(), LONGEST_ANSWER).await;
        let loaded = loaded.map_err(to_package)?;
        Ok(String::from_utf8_lossy(&loaded.body).into_owned())
    }

    async fn addon(&self, name: &str) -> Result<hp_extensions::store::Addon, PackageProblem> {
        let page = self.inner.sources.stores.mozilla_page(name);
        read_mozilla(&self.answer(&page).await?)
    }

    pub async fn delete(&self, ids: Vec<ExtensionId>) -> Result<(), CoreError> {
        let _turn = self.inner.turn.lock().await;
        let known = self.inner.store.extensions().list().await?;
        self.inner.store.extensions().delete(ids.clone()).await?;
        for old in known
            .into_iter()
            .filter(|known| ids.contains(&known.card.id))
        {
            self.throw_away(old.folder);
            if let Some(waiting) = old.waiting {
                self.throw_away(waiting.folder);
            }
        }
        self.tell();
        Ok(())
    }

    /// Looks for newer versions and tells what has come of it.
    pub async fn check_updates(&self) -> Result<ExtensionUpdates, CoreError> {
        let _look = self.inner.look.lock().await;
        let _checking = Checking::begin(self);
        let mut round = Round::default();
        // Downloads and packages make it too large for the future of every command.
        Box::pin(self.update_all(&mut round)).await?;
        if let Some(problem) = round.unreachable {
            return Err(problem.into());
        }
        let known = self.inner.store.extensions().list().await?;
        Ok(ExtensionUpdates {
            updated: round.updated,
            waiting: known.iter().filter(|known| known.waiting.is_some()).count(),
        })
    }

    async fn update_all(&self, round: &mut Round) -> Result<(), CoreError> {
        let known = self.inner.store.extensions().list().await?;
        let (chrome, others): (Vec<_>, Vec<_>) = known
            .into_iter()
            .filter(|known| known.card.origin != Origin::File)
            .partition(|known| known.card.origin == Origin::ChromeStore);
        for together in chrome.chunks(TOGETHER) {
            let ids = together.iter().map(|known| {
                let id = known.card.description.browser_id.as_str();
                (id, self.version_here(known))
            });
            let address = self
                .inner
                .sources
                .stores
                .chrome_versions(ids, &self.chromium());
            // A refusal of the whole question says nothing about any of them.
            let answer = self
                .answer(&address)
                .await
                .map_err(|problem| match problem {
                    PackageProblem::NotFound => PackageProblem::Network,
                    other => other,
                });
            for known in together {
                let id = &known.card.description.browser_id;
                let newer = match &answer {
                    Ok(answer) => read_chrome_versions(answer, id),
                    Err(problem) => Err(*problem),
                };
                let newer = newer.map(|newer| newer.map(Next::InStore));
                self.update(known.clone(), newer, round).await?;
            }
        }
        for known in others {
            let newer = match &known.card.origin {
                Origin::Mozilla { slug } => {
                    let addon = self.addon(slug).await;
                    addon.map(|addon| Next::InStore(addon.newest))
                }
                Origin::Catalogue { entry } => {
                    let family = known.card.description.family;
                    let package = self.inner.sources.catalogue.package(entry, family);
                    let package = package.cloned().map(Next::Released);
                    package.ok_or(PackageProblem::NotFound)
                }
                Origin::ChromeStore | Origin::File => continue,
            };
            let newer = newer.map(Some);
            self.update(known, newer, round).await?;
        }
        Ok(())
    }

    async fn update(
        &self,
        known: Stored,
        newer: Result<Option<Next>, PackageProblem>,
        round: &mut Round,
    ) -> Result<(), CoreError> {
        let is_newer =
            |newer: &Next| compare_versions(newer.version(), self.version_here(&known)).is_gt();
        let brought = match newer {
            Ok(newer) => match newer.filter(is_newer) {
                Some(newer) => self.bring(&known, &newer).await.map(Some),
                None => Ok(None),
            },
            Err(problem) => Err(problem),
        };
        let _turn = self.inner.turn.lock().await;
        if !self.is_as_it_was(&known).await? {
            // The person has done something with it meanwhile, and that is newer than the answer.
            if let Ok(Some(version)) = brought {
                self.throw_away(version.folder);
            }
            return Ok(());
        }
        let mut new = known.clone();
        match brought {
            Ok(None) if known.card.problem.is_none() => return Ok(()),
            Ok(None) => new.card.problem = None,
            Ok(Some(version)) => round.updated += usize::from(self.renew(&mut new, version)),
            // Nothing is wrong with the extension: the person may simply be offline.
            Err(problem @ (PackageProblem::Network | PackageProblem::Proxy)) => {
                round.unreachable = Some(problem);
                return Ok(());
            }
            Err(problem) => new.card.problem = Some(problem),
        }
        self.put(new, Some(known)).await
    }

    async fn is_as_it_was(&self, known: &Stored) -> Result<bool, CoreError> {
        let now = self.inner.store.extensions().list().await?;
        Ok(now.contains(known))
    }

    /// The newest version whose files are here. One that waits for the person is newer than the
    /// other, and every version is newer than none.
    fn version_here<'a>(&self, known: &'a Stored) -> &'a str {
        let waiting = known.waiting.as_ref();
        let waiting = waiting.map(|version| (version.folder, &version.description));
        let mut versions = waiting
            .into_iter()
            .chain([(known.folder, &known.card.description)]);
        let here = versions.find(|(folder, _)| self.folder(*folder).exists());
        here.map_or("0", |(_, description)| &description.version)
    }

    async fn bring(&self, known: &Stored, newer: &Next) -> Result<Version, PackageProblem> {
        let (package, key) = match newer {
            Next::InStore(newer) => {
                let package = self.package(&newer.address, Some(&newer.sha256));
                (package.await?, None)
            }
            Next::Released(package) => (self.released(package).await?, package.key()),
        };
        let told = &known.card.description;
        let asked = Asked {
            family: Some(told.family),
            browser_id: Some(told.browser_id.clone()),
            version: Some(newer.version().to_owned()),
            is_vouched_for: true,
            is_signed_by_store: known.card.origin == Origin::ChromeStore,
            key,
        };
        let (folder, prepared) = self.prepare(Files::Package(package), asked).await?;
        Ok(version_in(folder, prepared))
    }

    /// Another version takes the place of the one that is there, unless it wants more than the
    /// person has agreed to: then it waits for their word. Tells whether it is there now.
    fn renew(&self, stored: &mut Stored, version: Version) -> bool {
        let agreed = &stored.card.description.rights;
        let wants = version.description.rights.beyond(agreed);
        if wants.is_empty() {
            self.replace(stored, version);
            return true;
        }
        stored.card.waiting = Some(Waiting {
            version: version.description.version.clone(),
            wants,
        });
        stored.waiting = Some(version);
        stored.card.problem = None;
        false
    }

    fn replace(&self, stored: &mut Stored, version: Version) {
        stored.folder = version.folder;
        stored.waiting = None;
        stored.card.description = version.description;
        stored.card.size = version.size;
        stored.card.icon = version.icon;
        stored.card.waiting = None;
        stored.card.problem = None;
        stored.card.updated_at = self.inner.clock.now_ms();
    }

    /// See [`ExtensionCard::newest_version`].
    pub async fn newest_version(&self, id: ExtensionId) -> Option<String> {
        let known = self.inner.store.extensions().get(id).await.ok()?;
        Some(known.card.newest_version().to_owned())
    }

    pub async fn accept_update(
        &self,
        request: ExtensionAcceptUpdate,
    ) -> Result<ExtensionCard, CoreError> {
        let _turn = self.inner.turn.lock().await;
        let extensions = self.inner.store.extensions();
        let known = extensions.get(request.extension_id).await?;
        let newest = known.card.newest_version();
        if request.version.is_some_and(|version| version != newest) {
            return Err(CoreError::Invalid {
                field: "version",
                reason: "another_version",
            });
        }
        let mut new = known.clone();
        if let Some(waiting) = new.waiting.take() {
            self.replace(&mut new, waiting);
            self.put(new.clone(), Some(known)).await?;
        }
        Ok(self.shown(new))
    }

    pub async fn create_set(&self, new: ExtensionSetCreate) -> Result<ExtensionSet, CoreError> {
        let set = ExtensionSet {
            id: ExtensionSetId::new(),
            name: new.name,
            extensions: new.extension_ids,
        };
        let sets = self.inner.store.extensions();
        sets.create_set(set.clone()).await?;
        self.tell();
        Ok(set)
    }

    pub async fn update_set(&self, change: ExtensionSetUpdate) -> Result<ExtensionSet, CoreError> {
        let set = self.inner.store.extensions().update_set(change).await?;
        self.tell();
        Ok(set)
    }

    pub async fn delete_set(&self, id: ExtensionSetId) -> Result<(), CoreError> {
        self.inner.store.extensions().delete_set(id).await?;
        self.tell();
        Ok(())
    }

    /// Answers with the profiles as they were before.
    pub async fn choose(&self, wish: ProfileExtensions) -> Result<ProfilesOutput, CoreError> {
        let ProfileExtensions {
            profile_ids,
            add_sets,
            remove_sets,
            add,
            remove,
        } = wish;
        let extensions = self.inner.store.extensions();
        let before = extensions.choose(profile_ids, move |chosen, sets| {
            let is_kept = |id: &ExtensionSetId| !remove_sets.contains(id) && !add_sets.contains(id);
            chosen.sets.retain(is_kept);
            chosen.sets.extend(&add_sets);
            for (ids, is_wanted) in [(&add, true), (&remove, false)] {
                for id in ids {
                    chosen.want(*id, is_wanted, sets);
                }
            }
        });
        Ok(ProfilesOutput {
            profiles: before.await?,
        })
    }

    /// See [`hp_engines::forget_extensions`].
    pub async fn deleted(&self) -> Result<Vec<String>, CoreError> {
        Ok(self.inner.store.extensions().deleted().await?)
    }

    /// What the browser of the profile gets, with the names of all that. An extension it does not
    /// take is left out, and the list where the person ticks them tells why.
    pub async fn of_profile(
        &self,
        card: &ProfileCard,
        browser_version: &str,
    ) -> Result<Vec<(Installed, String)>, CoreError> {
        if card.extensions == <_>::default() {
            return Ok(Vec::new());
        }
        let extensions = self.inner.store.extensions();
        let (known, sets) = (extensions.list().await?, extensions.sets().await?);
        let wanted = card.extensions.all(&sets).into_iter();
        let wanted = wanted.filter_map(|id| known.iter().find(|known| known.card.id == id));
        let fits = wanted.filter(|known| {
            let misfit = known.card.description.misfit(&card.engine, browser_version);
            misfit.is_none()
        });
        Ok(fits
            .map(|known| {
                let told = &known.card.description;
                let installed = Installed {
                    browser_id: told.browser_id.clone(),
                    folder: self.folder(known.folder),
                };
                (installed, told.name.first.clone())
            })
            .collect())
    }

    /// Deletes those of the `versions` nobody knows of any more.
    async fn tidy(&self, mut versions: Vec<Uuid>) {
        let known = match self.inner.store.extensions().folders().await {
            Ok(known) => known,
            Err(error) => {
                tracing::warn!(%error, "nobody can tell which old extensions are needed");
                return;
            }
        };
        versions.retain(|version| !known.contains(version));
        for version in versions {
            if let Err(error) = tokio::fs::remove_dir_all(self.folder(version)).await {
                tracing::warn!(%error, "an old version of an extension is not deleted");
            }
        }
    }
}

/// A folder with a name of another kind is of the person, who may have chosen where all this lies.
fn versions_in(root: &Path) -> Vec<Uuid> {
    let entries = std::fs::read_dir(root).into_iter().flatten().flatten();
    let version = |entry: std::fs::DirEntry| entry.file_name().to_str()?.parse().ok();
    entries.filter_map(version).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_of_the_person_is_no_version() {
        let root = tempfile::tempdir().unwrap();
        let version = Uuid::new_v4();
        for name in [version.to_string(), "Mine".to_owned()] {
            std::fs::create_dir(root.path().join(name)).unwrap();
        }
        assert_eq!(versions_in(root.path()), [version]);
        assert_eq!(versions_in(&root.path().join("missing")), [] as [Uuid; 0]);
    }
}
