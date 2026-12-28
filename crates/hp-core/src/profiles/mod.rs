//! Profiles, the bin, groups, stages and tags (07 §3, 08 §5): what the commands do.

mod folders;
mod presets;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use hp_domain::command::fingerprints::{
    DeviceModelsOutput, FingerprintOutput, FingerprintRead, FingerprintReadOutput,
    FingerprintRestore, FingerprintUpdate, ModelsOfDevice,
};
use hp_domain::command::profiles::{
    Changed, DataSize, MAX_CREATED, ProfileClone, ProfileCreate, ProfileList, ProfileListOutput,
    ProfileUpdate, ProfilesOutput, Purged,
};
use hp_domain::identity::{
    Computer, DeviceKind, EditProblem, Geo, Identity, IdentityEdit, IdentitySeed, ReplaceReason,
    WebRtc, user_agent,
};
use hp_domain::profile::{
    EngineId, LaunchOptions, MAX_START_PAGES, ProfileCard, ProfileKind, RunState, Startup,
    VersionId,
};
use hp_domain::query::{Now, ProfileQuery, Subject};
use hp_domain::{Clock, ProfileId, RouteId};
use hp_engines::{Packages, PackagesError};
use hp_store::Store;

use crate::error::CoreError;

pub(crate) use folders::ProfileFolders;

/// Reads the computer the profiles run on; [`hp_platform::os::computer`] outside the tests.
pub type ReadComputer = fn() -> Computer;

/// Draws the icon of an open profile: for the taskbar of Windows rows of RGBA, `SIDE` of
/// `hp_platform::taskbar` on each side, for the Dock of a Mac an ICNS file. `None`: the browser keeps
/// its own.
pub type DrawIcon = fn(&ProfileCard) -> Option<Vec<u8>>;

/// A cheap handle; clones share one state.
#[derive(Clone)]
pub(crate) struct ProfilesService {
    store: Store,
    clock: Arc<dyn Clock>,
    folders: ProfileFolders,
    packages: Packages,
    computer: ReadComputer,
    revision: Arc<AtomicU64>,
}

impl ProfilesService {
    pub fn new(
        store: Store,
        clock: Arc<dyn Clock>,
        folders: ProfileFolders,
        packages: Packages,
        computer: ReadComputer,
    ) -> Self {
        Self {
            store,
            clock,
            folders,
            packages,
            computer,
            revision: Arc::new(AtomicU64::new(0)),
        }
    }

    /// The version a new profile is pinned to.
    fn recommended(&self, engine: &EngineId) -> Result<VersionId, CoreError> {
        let entry = self.packages.index().recommended(engine);
        let entry = entry.ok_or(CoreError::Invalid {
            field: "engine",
            reason: "engine_unknown",
        })?;
        Ok(entry.version.clone())
    }

    /// Whoever wants another version than that has to name one that can be had or is there.
    async fn wanted(&self, engine: &EngineId, version: VersionId) -> Result<VersionId, CoreError> {
        let (packages, engine) = (self.packages.clone(), engine.clone());
        let look = move || {
            if packages.is_known(&engine, &version) {
                Ok(version)
            } else {
                Err(PackagesError::Unknown { engine, version })
            }
        };
        Ok(tokio::task::spawn_blocking(look).await??)
    }

    /// Call after every change. Answers with the new revision.
    pub fn bump(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// `states`: what the profiles that are not simply closed are doing.
    pub async fn list(
        &self,
        request: ProfileList,
        states: &HashMap<ProfileId, RunState>,
    ) -> Result<ProfileListOutput, CoreError> {
        let query = ProfileQuery::parse(&request.query.unwrap_or_default())?;
        // Read first: a change in between makes the list newer than its number, never older.
        let revision = self.revision();
        let mut items = self.store.profiles().list(request.in_trash).await?;
        if !query.is_empty() {
            let groups = names(self.store.groups().list().await?, |group| {
                (group.id, group.name.to_string())
            });
            let stages = names(self.store.stages().list().await?, |stage| {
                (stage.id, stage.name.to_string())
            });
            let routes = names(self.store.routes().list().await?, |route| {
                (route.id, route.name.to_string())
            });
            let sets = self.store.extensions().sets().await?;
            let extensions = names(self.store.extensions().list().await?, |known| {
                (known.card.id, known.card.description.name.first)
            });
            let unix_ms = self.clock.now_ms();
            let now = Now {
                unix_ms,
                utc_offset_ms: hp_platform::os::utc_offset_ms(unix_ms),
            };
            items.retain(|card| {
                let of_card = card.extensions.all(&sets);
                let of_card: Vec<&str> = of_card
                    .iter()
                    .filter_map(|id| Some(extensions.get(id)?.as_str()))
                    .collect();
                let subject = Subject {
                    extensions: &of_card,
                    card,
                    group: card.group_id.and_then(|id| Some(groups.get(&id)?.as_str())),
                    stage: card.stage_id.and_then(|id| Some(stages.get(&id)?.as_str())),
                    route: Some(card.route_id)
                        .filter(|id| *id != RouteId::DIRECT)
                        .and_then(|id| Some(routes.get(&id)?.as_str())),
                    state: states.get(&card.id).copied().unwrap_or_default(),
                };
                query.matches(&subject, now)
            });
        }
        Ok(ProfileListOutput { items, revision })
    }

    pub async fn create(&self, request: ProfileCreate) -> Result<ProfilesOutput, CoreError> {
        if !(1..=MAX_CREATED).contains(&request.count) {
            return Err(CoreError::Invalid {
                field: "count",
                reason: "count_out_of_range",
            });
        }
        check_launch(&request.launch)?;
        let version = match &request.engine_version {
            Some(version) => self.wanted(&request.engine, version.clone()).await?,
            None => self.recommended(&request.engine)?,
        };
        let preset = match request.preset_id {
            Some(id) => Some(self.preset_for(id, &request.engine).await?.parts),
            None => None,
        };
        let of_preset = preset.as_ref().and_then(|parts| parts.device);
        let kind = request.parts.device.or(of_preset).unwrap_or_default();
        if !kind.fits(&request.engine) {
            return Err(EditProblem::Device.into());
        }
        let computer = self.read_computer().await?;
        let generate = self.generator(computer.clone());
        let (engine, count) = (request.engine.clone(), request.count);
        let edit = IdentityEdit::from(request.parts.clone());
        let make = move || {
            let drawn = generate(&engine, kind);
            let whole = match &preset {
                Some(parts) => hp_fingerprint::taken_over(parts, &drawn, &computer),
                None => drawn,
            };
            hp_fingerprint::edited(&whole, &edit, &computer)
        };
        let make_all = move || (0..count).map(|_| make()).collect::<Result<_, _>>();
        let identities = tokio::task::spawn_blocking(make_all).await??;
        let rows = self.store.profiles();
        let profiles = rows.create(request, version, identities).await?;
        Ok(ProfilesOutput { profiles })
    }

    pub async fn update(&self, request: ProfileUpdate) -> Result<ProfileCard, CoreError> {
        if let Some(launch) = &request.patch.launch {
            check_launch(launch)?;
        }
        Ok(self.store.profiles().update(request).await?)
    }

    pub async fn duplicate(&self, request: ProfileClone) -> Result<ProfileCard, CoreError> {
        let ProfileClone {
            profile_id,
            name,
            engine,
            kind,
        } = request;
        let source = self.store.profiles().get(profile_id).await?;
        // Another device of the same kind: two profiles with one fingerprint are easily linked.
        let (old, _) = self.store.identities().get(profile_id).await?;
        let its = engine.as_ref().unwrap_or(&source.engine);
        let computer = self.read_computer().await?;
        let device = old.kind().nearest(its);
        let mut identity = self.generator(computer)(its, device);
        keep_choices(&mut identity, &old);
        // Firefox knows nothing of it, so there the person has said nothing about it either.
        if *its == source.engine {
            identity.noise = old.noise;
        }
        let engine = engine
            .map(|engine| Ok::<_, CoreError>((self.recommended(&engine)?, engine)))
            .transpose()?;
        let copy = self
            .store
            .profiles()
            .duplicate(profile_id, identity, move |card| {
                card.name = name;
                card.device = device;
                if let Some(kind) = kind {
                    card.kind = kind;
                }
                if let Some((version, engine)) = engine
                    && engine != card.engine
                {
                    card.engine = engine;
                    card.engine_version = Some(version);
                }
            })
            .await?;
        Ok(copy)
    }

    /// The language and the time zone of this computer.
    pub async fn here(&self) -> Result<Option<(String, String)>, CoreError> {
        let computer = tokio::task::spawn_blocking(self.computer).await?;
        Ok(computer.language.zip(computer.time_zone))
    }

    /// What draws identities on this `computer`, each from its own seed.
    fn generator(
        &self,
        computer: Computer,
    ) -> impl Fn(&EngineId, DeviceKind) -> Identity + Send + use<> {
        let now = self.clock.now_ms();
        move |engine: &EngineId, kind: DeviceKind| {
            hp_fingerprint::generate(engine, kind, &computer, IdentitySeed::random(), now)
        }
    }

    pub async fn fingerprint(&self, id: ProfileId) -> Result<FingerprintOutput, CoreError> {
        let (identity, history) = self.store.identities().get(id).await?;
        let computer = self.read_computer().await?;
        let card = self.store.profiles().get(id).await?;
        let own = identity.user_agent.as_deref();
        let version = card.engine_version.as_ref().map_or("", VersionId::as_str);
        Ok(FingerprintOutput {
            user_agent: user_agent(own, &identity.os, &card.engine, version),
            checked: self.store.identities().last_check(id).await?,
            checking: None,
            choices: hp_fingerprint::choices(&identity, &computer),
            identity,
            history,
        })
    }

    /// The ready devices a profile in this browser can pass for here.
    pub async fn models(&self, engine: &EngineId) -> Result<DeviceModelsOutput, CoreError> {
        let computer = self.read_computer().await?;
        let of = |device| ModelsOfDevice {
            device,
            models: hp_fingerprint::models(device, engine, &computer),
        };
        let devices = DeviceKind::ALL.into_iter();
        let devices = devices.filter(|device| device.fits(engine)).map(of);
        Ok(DeviceModelsOutput {
            devices: devices.filter(|of| !of.models.is_empty()).collect(),
        })
    }

    pub async fn read_computer(&self) -> Result<Computer, CoreError> {
        Ok(tokio::task::spawn_blocking(self.computer).await?)
    }

    pub async fn edit_fingerprint(
        &self,
        request: FingerprintUpdate,
    ) -> Result<FingerprintOutput, CoreError> {
        let FingerprintUpdate { profile_id, edit } = request;
        let (identity, _) = self.store.identities().get(profile_id).await?;
        let new = hp_fingerprint::edited(&identity, &edit, &self.read_computer().await?)?;
        if new != identity {
            let identities = self.store.identities();
            identities
                .replace(profile_id, new, ReplaceReason::Edit)
                .await?;
        }
        self.fingerprint(profile_id).await
    }

    /// What a text brought from elsewhere would change.
    pub async fn read_fingerprint(
        &self,
        request: FingerprintRead,
    ) -> Result<FingerprintReadOutput, CoreError> {
        let (identity, _) = self.store.identities().get(request.profile_id).await?;
        let computer = self.read_computer().await?;
        let (edit, left_out) = hp_fingerprint::read(&request.text, &identity, &computer)?;
        Ok(FingerprintReadOutput { edit, left_out })
    }

    pub async fn regenerate(&self, ids: Vec<ProfileId>) -> Result<Changed, CoreError> {
        let generate = self.generator(self.read_computer().await?);
        let mut identities = Vec::with_capacity(ids.len());
        for id in ids {
            let card = self.store.profiles().get(id).await?;
            let (mut old, _) = self.store.identities().get(id).await?;
            let mut new = generate(&card.engine, old.kind().nearest(&card.engine));
            if card.kind == ProfileKind::Disposable && !old.has_own_place {
                // Where it has been nobody is to know. The next start fits it anew.
                old.geo = None;
            }
            keep_choices(&mut new, &old);
            // With the pictures of this computer all of its new devices would look the same.
            let can = card.engine == EngineId::ALIASMODE;
            new.noise = can && (old.noise || card.has_new_fingerprint_each_time());
            identities.push((id, new));
        }
        let rows = self.store.identities();
        let reason = ReplaceReason::Regenerate;
        let count = rows.replace_all(identities, reason).await?;
        Ok(Changed { count })
    }

    pub async fn restore_fingerprint(
        &self,
        request: FingerprintRestore,
    ) -> Result<FingerprintOutput, CoreError> {
        let FingerprintRestore {
            profile_id,
            history_id,
        } = request;
        self.store
            .identities()
            .restore(profile_id, history_id)
            .await?;
        self.fingerprint(profile_id).await
    }

    pub async fn trash(&self, ids: Vec<ProfileId>) -> Result<Changed, CoreError> {
        let count = self.store.profiles().trash(ids).await?;
        Ok(Changed { count })
    }

    pub async fn restore(&self, ids: Vec<ProfileId>) -> Result<Changed, CoreError> {
        let count = self.store.profiles().restore(ids).await?;
        Ok(Changed { count })
    }

    pub async fn data_size(&self, ids: Vec<ProfileId>) -> Result<DataSize, CoreError> {
        let folders = self.folders.clone();
        let bytes = tokio::task::spawn_blocking(move || folders.size(&ids)).await?;
        Ok(DataSize { bytes })
    }

    /// Deletes profiles from the bin with their data (08 §5). A profile whose files are in use
    /// stays in the bin untouched.
    pub async fn purge(&self, ids: Vec<ProfileId>) -> Result<Purged, CoreError> {
        let _alone = self.folders.alone().await;
        let in_trash = self.store.profiles().in_trash(ids).await?;
        let wanted = in_trash.len();
        let folders = self.folders.clone();
        let set_aside = tokio::task::spawn_blocking(move || folders.set_aside(in_trash)).await?;
        let kept = wanted - set_aside.len();
        let deleted = self.store.profiles().delete(set_aside.clone()).await;
        let gone: HashSet<ProfileId> = deleted.iter().flatten().copied().collect();
        let (gone, staying): (Vec<_>, Vec<_>) =
            set_aside.into_iter().partition(|id| gone.contains(id));
        let folders = self.folders.clone();
        // Somebody may have taken one out of the bin meanwhile.
        tokio::task::spawn_blocking(move || folders.put_back(&staying)).await?;
        deleted?;
        let (folders, count) = (self.folders.clone(), gone.len());
        // Gigabytes may take a while; whoever asked need not wait for them.
        tokio::task::spawn_blocking(move || folders.delete_set_aside(&gone));
        Ok(Purged { count, kept })
    }

    pub async fn empty_trash(&self) -> Result<Purged, CoreError> {
        let everything = self.store.profiles().in_trash_since(i64::MAX).await?;
        self.purge(everything).await
    }

    /// Purges what has been in the bin for longer than `days`.
    pub async fn purge_older_than(&self, days: u16) -> Result<Purged, CoreError> {
        const DAY: i64 = 24 * 60 * 60 * 1000;
        let moment = self.clock.now_ms() - i64::from(days) * DAY;
        let expired = self.store.profiles().in_trash_since(moment).await?;
        self.purge(expired).await
    }

    /// Deletes what a crash has left in temporary folders. Call before anybody needs a new one.
    pub fn drop_leftovers(&self) {
        let leftovers = self.folders.all_temporary();
        tokio::task::spawn_blocking(move || {
            for folder in leftovers {
                folders::delete_folder(&folder);
            }
        });
    }

    /// Finishes what a crash has interrupted: folders set aside come back to the profiles that
    /// still exist, the others are deleted.
    pub async fn tidy_folders(&self) -> Result<(), CoreError> {
        let _alone = self.folders.alone().await;
        let mut known = self.store.profiles().list(true).await?;
        known.extend(self.store.profiles().list(false).await?);
        let known = known.into_iter().map(|card| card.id).collect();
        let folders = self.folders.clone();
        Ok(tokio::task::spawn_blocking(move || folders.tidy(&known)).await?)
    }
}

/// Another device in the same place as the `old` one, and what the person has said of its calls and
/// of where it is stays.
fn keep_choices(new: &mut Identity, old: &Identity) {
    new.webrtc = match old.webrtc {
        // The nearest it can do.
        WebRtc::Off if new.engine() == EngineId::ALIASMODE => WebRtc::Connections,
        webrtc => webrtc,
    };
    new.has_own_place = old.has_own_place;
    if let Some(geo) = &old.geo
        && let Some(main) = geo.languages.first()
    {
        new.geo = Some(Geo {
            languages: hp_fingerprint::languages(main, &new.seed),
            ..geo.clone()
        });
    }
}

fn names<T, K: std::hash::Hash + Eq>(
    items: Vec<T>,
    name: impl Fn(T) -> (K, String),
) -> HashMap<K, String> {
    items.into_iter().map(name).collect()
}

fn check_launch(launch: &LaunchOptions) -> Result<(), CoreError> {
    match &launch.startup {
        Startup::Pages(pages) if pages.is_empty() || pages.len() > MAX_START_PAGES => {
            Err(CoreError::Invalid {
                field: "launch",
                reason: "start_pages_out_of_range",
            })
        }
        _ => Ok(()),
    }
}
