//! Profiles in one file (08 §4): out of this computer and into it. Whatever goes wrong, half a
//! profile never stays behind.

mod file;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hp_domain::command::transfer::{
    FileContents, FileProfile, ProfileExport, ProfileExportOutput, ProfileImport,
    ProfileImportLook, ProfileImportOutput,
};
use hp_domain::extension::ExtensionCard;
use hp_domain::route::Password;
use hp_domain::session::{SealProblem, SessionState};
use hp_domain::{Clock, ProfileId};
use hp_engines::EngineIndex;
use hp_store::{Known, Luggage, Store, Stored, Vault, VaultKey};
use uuid::Uuid;

pub use file::TransferProblem;
use file::{About, Brought, Data, Source};

use crate::error::CoreError;
use crate::extensions::ExtensionsService;
use crate::profiles::ProfileFolders;
use crate::seal::{Hears, SealService, files};
use crate::sessions::SessionsService;

/// What the service works with.
pub(crate) struct TransferParts {
    pub store: Store,
    pub vault: Vault,
    pub clock: Arc<dyn Clock>,
    pub folders: ProfileFolders,
    pub index: EngineIndex,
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
        } = request;
        if ids.is_empty() {
            return Err(TransferProblem::Nothing.into());
        }
        if password.is_empty() {
            return self.export_settings(ids, path.into(), hears).await;
        }
        let parts = &*self.0;
        let known = parts.sessions.cards(&ids).await?;
        let password = crate::sessions::judge(&password, &known)?;
        let lock = parts.seals.prepare(password).await?;
        // Nobody opens them until their data have been read.
        let moving = SessionState::Moving { done: 0, whole: 0 };
        let held = parts.sessions.hold(&ids, &moving);
        held.tell(0, 0);
        let mut luggage = parts
            .store
            .transfer()
            .pack(ids.clone(), Some(parts.vault.key().await?))
            .await?;
        let mut without_data: Vec<ProfileId> = ids;
        without_data.retain(|id| !held.has(*id));
        let mut sources = self.extensions_of(&luggage);
        let mut data = Vec::new();
        for profile in &mut luggage.profiles {
            let id = profile.card().id;
            if without_data.contains(&id) {
                profile.leave_data();
                continue;
            }
            let folder = parts.folders.path(id);
            let source = match profile.sealed() {
                None => Source::Data {
                    id,
                    engine: profile.card().engine.clone(),
                    folder,
                },
                // Nobody has opened it yet, so it has nothing to take along.
                Some(sealed) if sealed.written.generation == 0 => continue,
                Some(sealed) => {
                    let key = sealed.envelope.key_id;
                    let generation = sealed.written.generation;
                    // What a crash has left in the open is newer than the archive.
                    let found = files::find(&parts.folders, id, generation, key);
                    if folder.exists() || found != Some(generation) {
                        without_data.push(id);
                        profile.leave_data();
                        continue;
                    }
                    let archive = parts.folders.archive(id, generation, files::WHOLE);
                    Source::Sealed { id, archive }
                }
            };
            data.push(source);
        }
        let count = luggage.profiles.len();
        let mut about = About::new(env!("CARGO_PKG_VERSION"), parts.clock.now_ms(), luggage);
        let (envelope, key) = lock.for_file()?;
        let bytes = blocking(move || {
            for source in &data {
                about.data.push(describe(source)?);
            }
            sources.extend(data);
            let hears = |done, whole| {
                let are_free = held.tell(done, whole);
                hears(done, whole) && are_free
            };
            let lock = Some((envelope, &key));
            file::write(Path::new(&path), lock, &about, &sources, &hears)
        });
        Ok(ProfileExportOutput {
            count,
            bytes: bytes.await?,
            without_data,
        })
    }

    /// Nothing secret goes along, so the file has no password.
    async fn export_settings(
        &self,
        ids: Vec<ProfileId>,
        path: PathBuf,
        hears: Hears,
    ) -> Result<ProfileExportOutput, CoreError> {
        let parts = &*self.0;
        let mut luggage = parts.store.transfer().pack(ids, None).await?;
        for profile in &mut luggage.profiles {
            profile.leave_data();
        }
        let (count, sources) = (luggage.profiles.len(), self.extensions_of(&luggage));
        let about = About::new(env!("CARGO_PKG_VERSION"), parts.clock.now_ms(), luggage);
        let written =
            blocking(move || file::write(&path, None, &about, &sources, &|a, b| hears(a, b)));
        Ok(ProfileExportOutput {
            count,
            bytes: written.await?,
            without_data: Vec::new(),
        })
    }

    fn extensions_of(&self, luggage: &Luggage) -> Vec<Source> {
        let extensions = luggage
            .extensions
            .iter()
            .map(|extension| Source::Extension {
                id: extension.folder,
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
                    is_here: known.profiles.contains(&card.id),
                }
            })
            .collect();
        profiles.sort_by_key(|profile| profile.name.key());
        Ok(FileContents {
            is_locked: false,
            made_at: about.made_at,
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
        } = request;
        let parts = &*self.0;
        let path = PathBuf::from(path);
        let About {
            mut luggage, data, ..
        } = self.read(path.clone(), password.clone()).await?;
        let key = self.key(&luggage).await?;
        let known = self.known(&luggage, key.clone()).await?;
        let wanted: HashSet<ProfileId> = profile_ids.into_iter().collect();
        luggage.keep_only(&(&wanted - &known.profiles));
        if luggage.profiles.is_empty() {
            return Err(TransferProblem::Nothing.into());
        }
        for card in luggage
            .profiles
            .iter_mut()
            .filter_map(|one| one.open_card())
        {
            // Its version may have been taken back since, or it is older than all we know.
            if parts
                .index
                .find(&card.engine, &card.engine_version)
                .is_none()
                && let Some(entry) = parts.index.recommended(&card.engine)
            {
                card.engine_version.clone_from(&entry.version);
            }
        }
        let new: HashMap<Uuid, ExtensionCard> = luggage
            .extensions
            .iter()
            .filter(|extension| !known.extensions.contains(&extension.card.id))
            .map(|extension| (extension.folder, extension.card.clone()))
            .collect();
        let ids: HashSet<ProfileId> = luggage.profiles.iter().map(|one| one.card().id).collect();
        let (folders, into) = (new.keys().copied().collect(), parts.folders.temporary());
        let brought = blocking(move || {
            let hears = |done, whole| hears(done, whole);
            file::bring_out(&path, password.expose(), &ids, &folders, into, &hears)
        });
        let brought = brought.await?;
        let mut extensions = Vec::new();
        for (folder, card) in new {
            let from = brought.extension(folder);
            match parts.extensions.take_in(&card, &from).await {
                Ok(extension) => extensions.push(extension),
                // The profile is worth more than one of its extensions.
                Err(problem) => tracing::warn!(?problem, "an extension of a file is left out"),
            }
        }
        let folders = parts.folders.clone();
        let placed = blocking(move || {
            let mut placed = Placed::new(folders);
            placed.take(&brought, &luggage, &data)?;
            Ok((placed, luggage))
        });
        let (placed, luggage) = self.or_give_back(&extensions, placed.await)?;
        let transfer = parts.store.transfer();
        let unpacked = transfer.unpack(luggage, extensions.clone(), key).await;
        let profile_ids = self.or_give_back(&extensions, unpacked)?;
        placed.stay();
        parts.extensions.tell();
        Ok(ProfileImportOutput { profile_ids })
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
    let bytes = source.weigh()?;
    let (profile_id, cookie_key) = match source {
        Source::Data { id, folder, .. } => (*id, hp_engines::cookie_key(folder)),
        Source::Sealed { id, .. } => (*id, None),
        Source::Extension { .. } => return Err(TransferProblem::Disk),
    };
    Ok(Data {
        profile_id,
        bytes,
        cookie_key,
    })
}

/// The data of new profiles in their places. They go away again unless the database takes the
/// profiles in.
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
        for profile in &luggage.profiles {
            let id = profile.card().id;
            let Some(data) = data.iter().find(|data| data.profile_id == id) else {
                continue;
            };
            // Nobody knows of a profile with this id, so what lies there is left of a crash.
            for place in [self.folders.path(id), self.folders.archives(id)] {
                if place.exists() {
                    self.folders.throw_away(&place)?;
                }
            }
            self.ids.push(id);
            if let Some(sealed) = profile.sealed() {
                let (from, generation) = (brought.sealed(id), sealed.written.generation);
                std::fs::create_dir_all(self.folders.archives(id))?;
                let place = self.folders.archive(id, generation, files::WHOLE);
                std::fs::rename(from, place)?;
                let found = files::find(&self.folders, id, generation, sealed.envelope.key_id);
                if found != Some(generation) {
                    return Err(TransferProblem::Damaged);
                }
                continue;
            }
            let from = brought.data(id);
            // A browser that has kept nothing has no folder in the file.
            std::fs::create_dir_all(&from)?;
            if let Some(key) = &data.cookie_key {
                hp_engines::bind_cookie_key(&from, key)?;
            }
            std::fs::rename(from, self.folders.path(id))?;
        }
        Ok(())
    }

    fn stay(mut self) {
        self.ids.clear();
    }
}

impl Drop for Placed {
    fn drop(&mut self) {
        for id in std::mem::take(&mut self.ids) {
            for place in [self.folders.path(id), self.folders.archives(id)] {
                if place.exists()
                    && let Err(error) = self.folders.throw_away(&place)
                {
                    tracing::warn!(%error, "data without a profile stay on the disk");
                }
            }
        }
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
