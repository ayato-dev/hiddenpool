//! What the core is built from.

use std::sync::Arc;

use hp_crypto::password::Effort;
use hp_domain::Clock;
use hp_engines::{EngineIndex, GEO_SOURCE, TOOLS};
use hp_extensions::catalogue::CATALOGUE;
use hp_extensions::store::Stores;
use hp_platform::keychain::Keychain;

use crate::app_env::AppEnv;
use crate::profiles::{DrawIcon, ReadComputer};
use crate::seal::Measure;
use crate::settings::SettingsService;
use crate::updates::UpdateSource;

/// What the core is built from.
pub struct CoreDeps {
    pub store: hp_store::Store,
    pub clock: Arc<dyn Clock>,
    pub settings: SettingsService,
    pub env: AppEnv,
    pub index: EngineIndex,
    pub computer: ReadComputer,
    pub keychain: Arc<dyn Keychain>,
    pub(super) draw_icon: DrawIcon,
    pub(super) geo_source: String,
    pub(super) stores: Stores,
    /// The list of ready extensions.
    pub(super) catalogue: String,
    /// The list of the programs that ways need.
    pub(super) tools: String,
    pub(super) updates: UpdateSource,
    pub(super) system_proxy: fn() -> Option<String>,
    pub(super) measure_password: Measure,
    pub(super) are_browsers_unseen: bool,
    #[cfg(feature = "test-support")]
    pub(super) hooks: super::TestHooks,
}

impl std::fmt::Debug for CoreDeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreDeps").finish_non_exhaustive()
    }
}

impl CoreDeps {
    #[must_use]
    pub fn new(
        store: hp_store::Store,
        clock: Arc<dyn Clock>,
        settings: SettingsService,
        env: AppEnv,
        index: EngineIndex,
        computer: ReadComputer,
        keychain: Arc<dyn Keychain>,
    ) -> Self {
        Self {
            store,
            clock,
            settings,
            env,
            index,
            computer,
            keychain,
            draw_icon: |_| None,
            geo_source: GEO_SOURCE.to_owned(),
            stores: Stores::default(),
            catalogue: CATALOGUE.to_owned(),
            tools: TOOLS.to_owned(),
            updates: UpdateSource::default(),
            system_proxy: hp_platform::os::system_proxy,
            measure_password: Effort::measure,
            are_browsers_unseen: false,
            #[cfg(feature = "test-support")]
            hooks: super::TestHooks::default(),
        }
    }

    /// Open profiles get icons of their own instead of those of their browsers.
    #[must_use]
    pub fn with_icons(mut self, draw: DrawIcon) -> Self {
        self.draw_icon = draw;
        self
    }
}
