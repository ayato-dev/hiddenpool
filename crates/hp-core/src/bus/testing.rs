//! What tests change in the core and look at.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hp_crypto::password::Effort;
use hp_domain::command::registry::CommandName;
use hp_extensions::store::Stores;

use super::{Core, CoreDeps};
use crate::updates::UpdateSource;

type Gate = Arc<
    dyn Fn(CommandName) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
        + Send
        + Sync,
>;

/// Test-only points inside the pipeline.
#[derive(Clone, Default)]
pub struct TestHooks {
    before_handler: Option<Gate>,
    /// How many times each handler ran.
    calls: Arc<Mutex<HashMap<CommandName, u64>>>,
}

impl std::fmt::Debug for TestHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestHooks").finish_non_exhaustive()
    }
}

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
            ..Self::default()
        }
    }

    fn calls(&self) -> MutexGuard<'_, HashMap<CommandName, u64>> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl CoreDeps {
    /// Another place to get the base of addresses from.
    #[must_use]
    pub fn with_geo_source(mut self, url: &str) -> Self {
        url.clone_into(&mut self.geo_source);
        self
    }

    /// Another place for newer versions, with the key of another author.
    #[must_use]
    pub fn with_updates(mut self, source: UpdateSource) -> Self {
        self.updates = source;
        self
    }

    /// Other stores of extensions than the real ones.
    #[must_use]
    pub fn with_stores(mut self, stores: Stores) -> Self {
        self.stores = stores;
        self
    }

    /// The programs that ways need are looked for where nobody answers, and Windows has no
    /// proxy: a test never goes to the internet.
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

    #[must_use]
    pub fn with_system_proxy(mut self, read: fn() -> Option<String>) -> Self {
        self.system_proxy = read;
        self
    }

    /// Real browsers open no windows.
    #[must_use]
    pub fn with_unseen_browsers(mut self, are_unseen: bool) -> Self {
        self.are_browsers_unseen = are_unseen;
        self
    }

    #[must_use]
    pub fn with_hooks(mut self, hooks: TestHooks) -> Self {
        self.hooks = hooks;
        self
    }
}

impl Core {
    /// Does the `work` in a browser with the fingerprint and the way of the profile.
    pub async fn in_a_strange_browser<W, T>(
        &self,
        id: hp_domain::ProfileId,
        work: impl FnOnce(hp_automation::Driver) -> W + Send,
    ) -> Result<T, hp_domain::session::LaunchProblem>
    where
        W: Future<Output = Result<T, hp_automation::DriveError>> + Send,
    {
        let done = self.inner.sessions.in_a_strange_browser(id, work).await;
        done.map(|(_, answer)| answer)
    }

    /// How many times the handler of `name` ran (a cached repeat does not run it).
    #[must_use]
    pub fn handler_calls(&self, name: CommandName) -> u64 {
        self.inner.hooks.calls().get(&name).copied().unwrap_or(0)
    }

    pub(super) async fn before_handler(&self, name: CommandName) {
        let hooks = &self.inner.hooks;
        *hooks.calls().entry(name).or_insert(0) += 1;
        if let Some(gate) = &hooks.before_handler {
            gate(name).await;
        }
    }
}
