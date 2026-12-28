//! The versions of the browsers together with the profiles that need them (02 §5.11).

use std::collections::HashMap;
use std::path::PathBuf;

use hp_domain::ProfileId;
use hp_domain::engine::EngineVersion;
use hp_domain::profile::{EngineId, ProfileCard, VersionId};
use hp_engines::{Packages, PackagesError};
use hp_store::{Pin, Store};

use crate::app_env::AppEnv;
use crate::error::CoreError;

#[derive(Debug, Clone)]
pub(crate) struct EnginesService {
    store: Store,
    pub packages: Packages,
    /// The folder with everything that has been downloaded.
    pub components: PathBuf,
}

/// Profiles of an older browser and the version they can go on to.
#[derive(Debug)]
pub(crate) struct Older {
    engine: EngineId,
    old: VersionId,
    new: VersionId,
    pub profile_ids: Vec<ProfileId>,
}

impl EnginesService {
    pub fn new(store: Store, packages: Packages, env: &AppEnv) -> Self {
        Self {
            store,
            packages,
            components: env.roots.components.clone(),
        }
    }

    pub async fn list(&self) -> Result<Vec<EngineVersion>, CoreError> {
        let packages = self.packages.clone();
        let mut versions = tokio::task::spawn_blocking(move || packages.list()).await?;
        let mut pinned = self.store.profiles().pins().await?;
        for version in &mut versions {
            let key = (version.engine.clone(), Some(version.version.clone()));
            version.profiles = pinned.remove(&key).unwrap_or_default();
        }
        Ok(versions)
    }

    /// Profiles whose version can be neither opened nor brought any more go on with the one new
    /// profiles get. Call when the list of versions may be another one than theirs: after the
    /// start, after an import, and when a password shows what a profile is pinned to. Tells
    /// whether there were any.
    pub async fn leave_withdrawn(&self) -> Result<bool, CoreError> {
        let pinned = self.store.profiles().pins().await?;
        let (packages, components) = (self.packages.clone(), self.components.clone());
        let look = move || {
            // On a disk that is away the browsers are not gone.
            if !components.is_dir() {
                return Vec::new();
            }
            let successor = |(engine, old): Pin| {
                let new = packages.successor(&engine, old.as_ref())?;
                Some((engine, old, new))
            };
            pinned.into_keys().filter_map(successor).collect()
        };
        let withdrawn = tokio::task::spawn_blocking(look).await?;
        let are_any = !withdrawn.is_empty();
        for (engine, old, new) in withdrawn {
            tracing::info!(%engine, ?old, %new, "profiles leave a version nobody can bring");
            let rows = self.store.profiles();
            rows.change_version(engine, old, new, None).await?;
        }
        Ok(are_any)
    }

    /// Those of the profiles for which there is a newer browser. What a locked one is pinned to
    /// nobody sees.
    pub fn older(&self, cards: &[ProfileCard]) -> Vec<Older> {
        let mut by_pin: HashMap<_, Vec<ProfileId>> = HashMap::new();
        for card in cards {
            if let Some(old) = &card.engine_version {
                let ids = by_pin.entry((&card.engine, old)).or_default();
                ids.push(card.id);
            }
        }
        let newer = |((engine, old), profile_ids): ((&EngineId, &VersionId), _)| {
            Some(Older {
                engine: engine.clone(),
                old: old.clone(),
                new: self.packages.newer(engine, old)?,
                profile_ids,
            })
        };
        by_pin.into_iter().filter_map(newer).collect()
    }

    /// Whether the newer browser is here. Fails when nobody is bringing it either.
    pub async fn is_newer_here(&self, older: &Older) -> Result<bool, CoreError> {
        let packages = self.packages.clone();
        let (engine, version) = (older.engine.clone(), older.new.clone());
        let look = move || {
            if packages.is_busy(&engine, &version) {
                return Ok(false);
            }
            if packages.is_in_place(&engine, &version) {
                return Ok(true);
            }
            Err(PackagesError::NotInstalled { engine, version })
        };
        Ok(tokio::task::spawn_blocking(look).await??)
    }

    /// Nobody may have the profiles open.
    pub async fn renew(&self, older: Older) -> Result<(), CoreError> {
        let Older {
            engine,
            old,
            new,
            profile_ids,
        } = older;
        let rows = self.store.profiles();
        let ids = Some(profile_ids);
        Ok(rows.change_version(engine, Some(old), new, ids).await?)
    }

    /// Refuses while a profile is pinned to the version.
    pub async fn remove(&self, engine: EngineId, version: VersionId) -> Result<(), CoreError> {
        let pin = (engine.clone(), Some(version.clone()));
        if self.store.profiles().pins().await?.contains_key(&pin) {
            return Err(CoreError::EnginePinned);
        }
        Ok(self.packages.remove(&engine, &version).await?)
    }
}
