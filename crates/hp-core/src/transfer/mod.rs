//! Profiles in one file (08 §4): out of this computer and into it. Whatever goes wrong, half a
//! profile never stays behind.

mod file;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hp_domain::command::transfer::{
    FileContents, FilePart, FileProfile, ProfileExport, ProfileExportOutput, ProfileImport,
    ProfileImportLook, ProfileImportOutput,
};
use hp_domain::extension::Description;
use hp_domain::route::Password;
use hp_domain::session::{SealProblem, SessionState};
use hp_domain::{Clock, ProfileId};
use hp_platform::files::patiently;
use hp_store::{Known, Luggage, Store, Stored, Vault, VaultKey};
use uuid::Uuid;

pub use file::TransferProblem;
use file::{About, Brought, Data, Source, Wanted};

use crate::engines::EnginesService;
use crate::error::CoreError;
use crate::extensions::ExtensionsService;
use crate::profiles::ProfileFolders;
use crate::seal::{Hears, SealService, files};
use crate::sessions::SessionsService;

/// No profile has been sealed that often: whoever says so has made the number up.
const LAST_GENERATION: u64 = u32::MAX as u64;

/// What the service works with.
pub(crate) struct TransferParts {
    pub store: Store,
    pub vault: Vault,
    pub clock: Arc<dyn Clock>,
    pub folders: ProfileFolders,
    pub engines: EnginesService,
    pub extensions: ExtensionsService,
    pub seals: SealService,
    pub sessions: SessionsService,
}

/// A cheap handle; clones share one state.
#[derive(Clone)]
pub(crate) struct TransferService(Arc<TransferParts>);

/// Runs blocking work with files; a panic in it is a fault of the disk for whoever asks.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, TransferProblem> + Send + 'static,
) -> Result<T, TransferProblem> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| {
            tracing::error!(%error, "work with a file of profiles fell over");
            Err(TransferProblem::Disk)
        })
}

impl TransferService {
    pub fn new(parts: TransferParts) -> Self {
        Self(Arc::new(parts))
    }

    pub async fn export(
        &self,
        request: ProfileExport,
        hears: Hears,
    ) -> Result<ProfileExportOutput, CoreError> {
        let ProfileExport {
            profile_ids: ids,
            path,
            password,
            mut without,
        } = request;
        if ids.is_empty() {
            return Err(TransferProblem::Nothing.into());
        }
        let parts = &*self.0;
        let (mut lock, mut secrets) = (None, None);
        if password.is_empty() {
            without.insert(FilePart::BrowserData);
        } else {
            let cards = parts.sessions.cards(&ids).await?;
            let names = cards.iter().map(|card| &card.name);
            let password = crate::sessions::judge(&password, names)?;
            lock = Some(parts.seals.prepare(password).await?.for_file()?);
            secrets = Some(parts.vault.key().await?);
        }
        // Nobody opens them until their data have been read.
        let read: &[ProfileId] = if without.contains(&FilePart::BrowserData) {
            &[]
        } else {
            &ids
        };
        let moving = SessionState::Moving { done: 0, whole: 0 };
        let held = parts.sessions.hold(read, &moving);
        held.tell(0, 0);
        let mut without_data = read.to_vec();
        without_data.retain(|id| !held.has(*id));
        for id in read.iter().filter(|id| held.has(**id)) {
            let brought = parts.seals.bring_in(*id).await;
            brought.map_err(TransferProblem::from)?;
        }
        let mut luggage = parts.store.transfer().pack(ids, secrets).await?;
        for part in &without {
            luggage.leave(*part);
        }
        let mut sources = self.extensions_of(&luggage);
        let mut data = Vec::new();
        for profile in &mut luggage.profiles {
            let id = profile.card().id;
            if !held.has(id) {
                profile.leave_data();
                continue;
            }
            let folder = parts.folders.path(id);
            let engine = profile.card().engine.clone();
            let Some(sealed) = profile.sealed_mut() else {
                let without = without.clone();
                data.push(Source::Data {
                    id,
                    engine,
                    folder,
                    without,
                });
                continue;
            };
            let (key, written) = (sealed.envelope.key_id, &mut sealed.written);
            match files::to_open(&parts.folders, id, written.generation, key) {
                // Nobody has opened it yet, so it has nothing to take along.
                Ok(0) if !folder.exists() => {}
                // The database may be older than the files.
                Ok(newest) if !folder.exists() => {
                    written.generation = newest;
                    let archive = parts.folders.archive(id, newest, files::WHOLE);
                    data.push(Source::Sealed { id, archive });
                }
                // What a crash has left in the open is newer than the archive.
                _ => {
                    without_data.push(id);
                    profile.leave_data();
                }
            }
        }
        let count = luggage.profiles.len();
        let mut about = About::new(env!("CARGO_PKG_VERSION"), parts.clock.now_ms(), luggage);
        let written = blocking(move || {
            let mut whole = 0;
            for source in &sources {
                whole += source.weigh()?;
            }
            for source in &data {
                let data = describe(source)?;
                whole += data.bytes;
                about.data.push(data);
            }
            sources.extend(data);
            let lost: BTreeSet<_> = sources.iter().flat_map(Source::lost_extensions).collect();
            let hears = |done, whole| {
                let are_free = held.tell(done, whole);
                hears(done, whole) && are_free
            };
            let lock = lock.as_ref().map(|(envelope, key)| (envelope.clone(), key));
            let bytes = file::write(Path::new(&path), lock, &about, &sources, whole, &hears)?;
            Ok((bytes, lost.into_iter().collect()))
        });
        let (bytes, lost_extensions) = written.await?;
        Ok(ProfileExportOutput {
            count,
            bytes,
            without_data,
            lost_extensions,
        })
    }

    fn extensions_of(&self, luggage: &Luggage) -> Vec<Source> {
        let extensions = luggage
            .extensions
            .iter()
            .map(|extension| Source::Extension {
                id: extension.folder,
                name: extension.card.description.name.first.clone(),
                folder: self.0.extensions.folder(extension.folder),
            });
        extensions.collect()
    }

    pub async fn look(&self, request: ProfileImportLook) -> Result<FileContents, CoreError> {
        let ProfileImportLook { path, password } = request;
        let about = match self.read(path.into(), password).await {
            Err(TransferProblem::Locked) => {
                return Ok(FileContents {
                    is_locked: true,
                    made_at: 0,
                    parts: BTreeSet::new(),
                    profiles: Vec::new(),
                    new_routes: 0,
                    new_extensions: Vec::new(),
                });
            }
            about => about?,
        };
        let known = self.known(&about.luggage, self.key(&about.luggage).await?);
        let known = known.await?;
        let luggage = &about.luggage;
        let is_new =
            |extension: &&hp_store::PackedExtension| !known.extensions.contains(&extension.card.id);
        let new_extensions = luggage.extensions.iter().filter(is_new);
        let new_routes = luggage.routes.iter();
        let mut profiles: Vec<FileProfile> = luggage
            .profiles
            .iter()
            .map(|profile| {
                let card = profile.card();
                FileProfile {
                    id: card.id,
                    name: card.name.clone(),
                    engine: profile.sealed().is_none().then(|| card.engine.clone()),
                    has_data: about.data_of(card.id).is_some(),
                    is_here: known.profiles.contains_key(&card.id),
                    is_in_trash: known.profiles.get(&card.id) == Some(&true),
                }
            })
            .collect();
        profiles.sort_by_key(|profile| profile.name.key());
        let mut parts = luggage.parts();
        if !about.data.is_empty() {
            parts.insert(FilePart::BrowserData);
        }
        let open = luggage.profiles.iter().filter(|it| it.sealed().is_none());
        let mut open = open.filter_map(|profile| about.data_of(profile.card().id));
        if open.any(|data| data.downloads != Some(0)) {
            parts.insert(FilePart::Downloads);
        }
        Ok(FileContents {
            is_locked: false,
            made_at: about.made_at,
            parts,
            profiles,
            new_routes: new_routes
                .filter(|route| !known.routes.contains(&route.id))
                .count(),
            new_extensions: new_extensions
                .map(|extension| extension.card.description.name.first.clone())
                .collect(),
        })
    }

    async fn read(&self, path: PathBuf, password: Password) -> Result<About, TransferProblem> {
        blocking(move || file::look(&path, password.expose())).await
    }

    async fn known(
        &self,
        luggage: &Luggage,
        key: Option<Arc<VaultKey>>,
    ) -> Result<Known, CoreError> {
        Ok(self.0.store.transfer().known(luggage, key).await?)
    }

    /// The key of the secrets, if a proxy brings its password.
    async fn key(&self, luggage: &Luggage) -> Result<Option<Arc<VaultKey>>, CoreError> {
        let mut routes = luggage.routes.iter();
        if routes.all(|route| route.password.is_empty()) {
            return Ok(None);
        }
        Ok(Some(self.0.vault.key().await?))
    }

    pub async fn import(
        &self,
        request: ProfileImport,
        hears: Hears,
    ) -> Result<ProfileImportOutput, CoreError> {
        let ProfileImport {
            path,
            password,
            profile_ids,
            mut without,
            route_ids,
            group_id,
        } = request;
        let parts = &*self.0;
        let path = PathBuf::from(path);
        let About {
            mut luggage,
            mut data,
            ..
        } = self.read(path.clone(), password.clone()).await?;
        let key = self.key(&luggage).await?;
        let known = self.known(&luggage, key.clone()).await?;
        let mut wanted: HashSet<ProfileId> = profile_ids.into_iter().collect();
        wanted.retain(|id| !known.profiles.contains_key(id));
        luggage.keep_only(&wanted);
        if luggage.profiles.is_empty() {
            return Err(TransferProblem::Nothing.into());
        }
        if !route_ids.is_empty() {
            without.insert(FilePart::Proxies);
        }
        for part in &without {
            luggage.leave(*part);
        }
        let new: HashMap<Uuid, Description> = luggage
            .extensions
            .iter()
            .filter(|extension| !known.extensions.contains(&extension.card.id))
            .map(|extension| (extension.folder, extension.card.description.clone()))
            .collect();
        let chosen: HashSet<ProfileId> = luggage.profiles.iter().map(|one| one.card().id).collect();
        let has_data = !without.contains(&FilePart::BrowserData);
        data.retain(|data| has_data && chosen.contains(&data.profile_id));
        for profile in &mut luggage.profiles {
            let id = profile.card().id;
            if !data.iter().any(|data| data.profile_id == id) {
                profile.leave_data();
            }
        }
        let wanted = Wanted::new(&luggage, &data, new.keys().copied().collect(), without);
        let into = parts.folders.temporary();
        let brought = blocking(move || {
            let hears = |done, whole| hears(done, whole);
            file::bring_out(&path, password.expose(), &wanted, into, &hears)
        });
        let brought = brought.await?;
        let (mut extensions, mut lost_extensions) = (Vec::new(), Vec::new());
        for (folder, told) in new {
            let from = brought.extension(folder);
            match parts.extensions.take_in(&told, &from).await {
                Ok(extension) => extensions.push(extension),
                // The profile is worth more than one of its extensions.
                Err(problem) => {
                    tracing::warn!(?problem, "an extension of a file is left out");
                    lost_extensions.push(told.name.first);
                }
            }
        }
        let folders = parts.folders.clone();
        let _alone = folders.alone().await;
        let placed = blocking(move || {
            let mut placed = Placed::new(folders);
            placed.take(&brought, &luggage, &data)?;
            Ok((placed, luggage))
        });
        let (placed, luggage) = self.or_give_back(&extensions, placed.await)?;
        let transfer = parts.store.transfer();
        let own = (route_ids, group_id);
        let unpacked = transfer.unpack(luggage, extensions.clone(), key, own);
        let unpacked = unpacked.await;
        let profile_ids = self.or_give_back(&extensions, unpacked)?;
        blocking(move || {
            placed.stay();
            Ok(())
        })
        .await?;
        parts.sessions.look_at_new(&profile_ids).await?;
        parts.extensions.tell();
        parts.engines.leave_withdrawn().await?;
        Ok(ProfileImportOutput {
            profile_ids,
            lost_extensions,
        })
    }

    /// The files of extensions nobody has taken in are not needed.
    fn or_give_back<T, E>(&self, extensions: &[Stored], done: Result<T, E>) -> Result<T, CoreError>
    where
        CoreError: From<E>,
    {
        if done.is_err() {
            for extension in extensions {
                self.0.extensions.throw_away(extension.folder);
            }
        }
        Ok(done?)
    }
}

/// What the file says about the data of a profile.
fn describe(source: &Source) -> Result<Data, TransferProblem> {
    let (profile_id, cookie_key) = match source {
        Source::Data { id, folder, .. } => (*id, hp_engines::cookie_key(folder)),
        Source::Sealed { id, .. } => (*id, None),
        Source::Extension { .. } => return Err(TransferProblem::Disk),
    };
    Ok(Data {
        profile_id,
        bytes: source.weigh()?,
        downloads: source.weigh_downloads()?,
        cookie_key,
    })
}

/// The data of new profiles beside their places. They go away again unless the database takes the
/// profiles in; after a crash the next start sees to that.
struct Placed {
    folders: ProfileFolders,
    ids: Vec<ProfileId>,
}

impl Placed {
    fn new(folders: ProfileFolders) -> Self {
        Self {
            folders,
            ids: Vec::new(),
        }
    }

    fn take(
        &mut self,
        brought: &Brought,
        luggage: &Luggage,
        data: &[Data],
    ) -> Result<(), TransferProblem> {
        let aside = self.folders.aside();
        for profile in &luggage.profiles {
            let id = profile.card().id;
            let Some(data) = data.iter().find(|data| data.profile_id == id) else {
                continue;
            };
            // Nobody knows of a profile with this id, so what lies there is left of a crash.
            self.folders.delete_set_aside(&[id]);
            self.ids.push(id);
            if let Some(sealed) = profile.sealed() {
                let (from, generation) = (brought.sealed(id), sealed.written.generation);
                // The next ones have to fit into the database as well.
                if generation > LAST_GENERATION {
                    return Err(TransferProblem::Damaged);
                }
                std::fs::create_dir_all(aside.archives(id))?;
                files::mark_foreign(&aside, id, generation)?;
                std::fs::rename(from, aside.archive(id, generation, files::WHOLE))?;
                let found = files::find(&aside, id, sealed.envelope.key_id);
                if found != Some(generation) {
                    return Err(TransferProblem::Damaged);
                }
                continue;
            }
            let from = brought.data(id);
            // A browser that has kept nothing has no folder in the file.
            std::fs::create_dir_all(&from)?;
            hp_engines::keep_only_data(&from)?;
            if let Some(key) = &data.cookie_key {
                hp_engines::bind_cookie_key(&from, key)?;
            }
            std::fs::rename(from, aside.path(id))?;
        }
        Ok(())
    }

    /// The database knows of them. What cannot be moved now is moved before somebody needs it.
    fn stay(mut self) {
        let ids = std::mem::take(&mut self.ids);
        for id in &ids {
            // An older database has forgotten a profile and not its data.
            if let Err(error) = patiently(|| self.folders.spare(*id)) {
                tracing::warn!(profile = %id, %error, "older data stay at the place of new ones");
            }
        }
        self.folders.put_back(&ids);
    }
}

impl Drop for Placed {
    fn drop(&mut self) {
        self.folders.delete_set_aside(&self.ids);
    }
}

impl From<SealProblem> for TransferProblem {
    fn from(problem: SealProblem) -> Self {
        match problem {
            SealProblem::NoRoom => Self::NoRoom,
            SealProblem::Busy => Self::Busy,
            SealProblem::Name => Self::Name,
            SealProblem::Stopped => Self::Stopped,
            SealProblem::Damaged | SealProblem::Missing | SealProblem::Newer => Self::Damaged,
            SealProblem::Locked | SealProblem::Disk => Self::Disk,
        }
    }
}
