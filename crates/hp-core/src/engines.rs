//! The versions of the browsers together with the profiles that need them (02 §5.11).

use std::collections::HashMap;

use hp_domain::engine::EngineVersion;
use hp_domain::profile::EngineId;
use hp_engines::Packages;
use hp_store::Store;

use crate::error::CoreError;

#[derive(Debug, Clone)]
pub(crate) struct EnginesService {
    store: Store,
    pub packages: Packages,
}

impl EnginesService {
    pub fn new(store: Store, packages: Packages) -> Self {
        Self { store, packages }
    }

    pub async fn list(&self) -> Result<Vec<EngineVersion>, CoreError> {
        let packages = self.packages.clone();
        let mut versions = tokio::task::spawn_blocking(move || packages.list()).await?;
        let mut pinned = self.pinned().await?;
        for version in &mut versions {
            let key = (version.engine.clone(), version.version.clone());
            version.profiles = pinned.remove(&key).unwrap_or_default();
        }
        Ok(versions)
    }

    /// Profiles by the version they are pinned to. Those in the bin may come back.
    async fn pinned(&self) -> Result<HashMap<(EngineId, String), usize>, CoreError> {
        let mut pinned = HashMap::new();
        for in_trash in [false, true] {
            for card in self.store.profiles().list(in_trash).await? {
                *pinned
                    .entry((card.engine, card.engine_version))
                    .or_default() += 1;
            }
        }
        Ok(pinned)
    }

    /// Refuses while a profile is pinned to the version.
    pub async fn remove(&self, engine: EngineId, version: String) -> Result<(), CoreError> {
        let key = (engine, version);
        if self.pinned().await?.contains_key(&key) {
            return Err(CoreError::EnginePinned);
        }
        Ok(self.packages.remove(&key.0, &key.1).await?)
    }
}
