#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions; each test file uses a different subset"
)]

use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use hp_core::{Core, CoreDeps, SettingsService, TestHooks};
use hp_domain::SystemClock;
use hp_domain::command::{Caller, Command, CommandBus, Envelope};
use hp_domain::event::CoreEvent;
use hp_domain::id::RequestId;
use hp_domain::settings::{FileSettings, Settings};
use hp_store::Store;
use serde_json::Value;
use tempfile::TempDir;
use tokio::sync::broadcast;

/// A core on a fresh database; the temporary directory lives as long as this value.
pub struct TestCore {
    pub core: Core,
    pub dir: TempDir,
    pub store: Store,
}

impl Deref for TestCore {
    type Target = Core;

    fn deref(&self) -> &Core {
        &self.core
    }
}

pub async fn build_core(hooks: TestHooks) -> TestCore {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(SystemClock);
    let store = Store::open(dir.path(), clock.clone()).await.unwrap();
    let settings = SettingsService::new(
        store.settings(),
        dir.path().join("settings.toml"),
        FileSettings::default(),
        Settings::default(),
    );
    let deps = CoreDeps::new(store.clone(), clock, settings).with_hooks(hooks);
    let core = Core::start(deps).unwrap();
    TestCore { core, dir, store }
}

pub async fn test_core() -> TestCore {
    build_core(TestHooks::default()).await
}

pub async fn test_core_with_events() -> (TestCore, broadcast::Receiver<CoreEvent>) {
    let core = test_core().await;
    let events = core.subscribe();
    (core, events)
}

pub fn env_for(caller: Caller, name: &str, params: Value) -> Envelope {
    Envelope {
        request_id: RequestId::new(),
        command: Command::from_json(name, params, &caller).unwrap(),
        caller,
        confirmed: false,
    }
}

pub fn cli_env(name: &str, params: Value) -> Envelope {
    env_for(Caller::Cli, name, params)
}

pub fn ui_env(name: &str, params: Value) -> Envelope {
    env_for(Caller::Ui, name, params)
}

pub async fn next_event(events: &mut broadcast::Receiver<CoreEvent>) -> CoreEvent {
    tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .unwrap()
        .unwrap()
}
