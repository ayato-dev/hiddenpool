//! What the core is built from.

use std::sync::Arc;
use std::time::Duration;

use hp_crypto::password::Effort;
use hp_domain::Clock;
use hp_domain::command::registry::CommandName;
use hp_engines::{EngineIndex, GEO_SOURCE, TOOLS};
use hp_extensions::store::Stores;
use hp_platform::keychain::Keychain;

use crate::app_env::AppEnv;
use crate::profiles::ReadComputer;
use crate::seal::Measure;
use crate::settings::SettingsService;
use crate::updates::UpdateSource;

#[cfg(feature = "test-support")]
type Gate = Arc<
    dyn Fn(CommandName) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
        + Send
        + Sync,
>;

/// Test-only points inside the pipeline.
#[cfg(feature = "test-support")]
#[derive(Clone, Default)]
pub struct TestHooks {
    pub(super) before_handler: Option<Gate>,
}

#[cfg(feature = "test-support")]
impl std::fmt::Debug for TestHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestHooks").finish_non_exhaustive()
    }
}

#[cfg(feature = "test-support")]
impl TestHooks {
    /// Makes every call of `name` wait for `delay` before its handler runs.
    #[must_use]
    pub fn delay(name: CommandName, delay: Duration) -> Self {
        Self {
            before_handler: Some(Arc::new(move |called| {
                Box::pin(async move {
                    if called == name {
                        tokio::time::sleep(delay).await;
                    }
                })
            })),
        }
    }
}

/// What the core is built from.
pub struct CoreDeps {
    pub store: hp_store::Store,
    pub clock: Arc<dyn Clock>,
    pub settings: SettingsService,
    pub env: AppEnv,
    pub index: EngineIndex,
    pub computer: ReadComputer,
    pub keychain: Arc<dyn Keychain>,
    pub(super) geo_source: String,
    pub(super) stores: Stores,
    /// The list of the programs that ways need.
    pub(super) tools: String,
    pub(super) updates: UpdateSource,
    pub(super) system_proxy: fn() -> Option<String>,
    pub(super) measure_password: Measure,
    #[cfg(feature = "test-support")]
    pub(super) hooks: TestHooks,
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
            geo_source: GEO_SOURCE.to_owned(),
            stores: Stores::default(),
            tools: TOOLS.to_owned(),
            updates: UpdateSource::default(),
            system_proxy: hp_platform::os::system_proxy,
            measure_password: Effort::measure,
            #[cfg(feature = "test-support")]
            hooks: TestHooks::default(),
        }
    }

    /// Another place to get the base of addresses from.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_geo_source(mut self, url: &str) -> Self {
        url.clone_into(&mut self.geo_source);
        self
    }

    /// Another place for newer versions, with the key of another author.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_updates(mut self, source: UpdateSource) -> Self {
        self.updates = source;
        self
    }

    /// Other stores of extensions than the real ones.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_stores(mut self, stores: Stores) -> Self {
        self.stores = stores;
        self
    }

    /// The programs that ways need are looked for where nobody answers, and Windows has no
    /// proxy: a test never goes to the internet.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn alone(mut self) -> Self {
        self.tools = self.tools.replace("https://", "http://127.0.0.1:1/");
        self.system_proxy = || None;
        // A real password takes a second, and tests have many of them.
        self.measure_password = || {
            Ok(Effort {
                memory_kib: 64,
                passes: 1,
                lanes: 1,
                ..Effort::new(1)?
            })
        };
        self
    }

    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_system_proxy(mut self, read: fn() -> Option<String>) -> Self {
        self.system_proxy = read;
        self
    }

    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_hooks(mut self, hooks: TestHooks) -> Self {
        self.hooks = hooks;
        self
    }
}
