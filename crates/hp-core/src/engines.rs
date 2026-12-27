//! The versions of the browsers together with the profiles that need them (02 §5.11).

use std::collections::HashMap;
use std::path::PathBuf;

use hp_domain::engine::EngineVersion;
use hp_domain::profile::{EngineId, VersionId};
use hp_engines::Packages;
use hp_store::Store;

use crate::app_env::AppEnv;
use crate::error::CoreError;

/// `None`: what stood there was no version.
type Pin = (EngineId, Option<VersionId>);

#[derive(Debug, Clone)]
pub(crate) struct EnginesService {
    store: Store,
    pub packages: Packages,
    /// The folder with everything that has been downloaded.
    components: PathBuf,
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
        let mut pinned = self.pinned().await?;
        for version in &mut versions {
            let key = (version.engine.clone(), Some(version.version.clone()));
            version.profiles = pinned.remove(&key).unwrap_or_default();
        }
        Ok(versions)
    }

    /// Profiles by the version they are pinned to. Those in the bin may come back, and what a
    /// locked one is pinned to nobody sees.
    async fn pinned(&self) -> Result<HashMap<Pin, usize>, CoreError> {
        let mut pinned = HashMap::new();
        for in_trash in [false, true] {
            let cards = self.store.profiles().list(in_trash).await?;
            for card in cards.into_iter().filter(|card| !card.is_locked()) {
                *pinned
                    .entry((card.engine, card.engine_version))
                    .or_default() += 1;
            }
        }
        Ok(pinned)
    }

    /// Profiles whose version can be neither opened nor brought any more go on with the one new
    /// profiles get. Call when the list of versions may be another one than theirs: after the
    /// start, after an import, and when a password shows what a profile is pinned to. Tells
    /// whether there were any.
    pub async fn leave_withdrawn(&self) -> Result<bool, CoreError> {
        let pinned = self.pinned().await?;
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
            self.store
                .profiles()
                .change_version(engine, old, new)
                .await?;
        }
        Ok(are_any)
    }

    /// Refuses while a profile is pinned to the version.
    pub async fn remove(&self, engine: EngineId, version: VersionId) -> Result<(), CoreError> {
        let pin = (engine.clone(), Some(version.clone()));
        if self.pinned().await?.contains_key(&pin) {
            return Err(CoreError::EnginePinned);
        }
        Ok(self.packages.remove(&engine, &version).await?)
    }
}
