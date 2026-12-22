#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions; each test file uses a different subset"
)]

use std::ops::Deref;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use hp_core::{AppEnv, Core, CoreDeps, EngineCatalogue, SettingsService, TestHooks};
use hp_domain::SystemClock;
use hp_domain::command::{Caller, Command, CommandBus, Envelope};
use hp_domain::event::CoreEvent;
use hp_domain::id::RequestId;
use hp_domain::identity::{Computer, Monitor, Os, OsFamily};
use hp_domain::profile::EngineId;
use hp_domain::settings::{FileSettings, Settings};
use hp_platform::paths::{AppMode, DataRoots};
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
    let env = portable_env(dir.path());
    let catalogue = EngineCatalogue::new([
        (EngineId::ALIASMODE, "159.0".to_owned()),
        (EngineId::CAMOUCAT, "158.0".to_owned()),
    ]);
    let deps =
        CoreDeps::new(store.clone(), clock, settings, env, catalogue, computer).with_hooks(hooks);
    let core = Core::start(deps).unwrap();
    TestCore { core, dir, store }
}

/// The same computer in every test.
pub fn computer() -> Computer {
    Computer {
        os: Os {
            family: OsFamily::Windows,
            version: "11".to_owned(),
        },
        cores: 16,
        monitor: Some(Monitor {
            width: 2560,
            height: 1440,
            scale_percent: 125,
        }),
        fonts: ["Arial", "Company Sans", "Segoe UI"]
            .map(String::from)
            .into(),
        language: Some("de-DE".to_owned()),
        time_zone: Some("Europe/Berlin".to_owned()),
    }
}

/// A portable program: the tests must not touch what starts with Windows on this computer.
pub fn portable_env(data: &Path) -> AppEnv {
    AppEnv {
        exe: data.join("hiddenpool.exe"),
        roots: DataRoots::from(
            data.to_path_buf(),
            AppMode::Portable,
            &FileSettings::default(),
        ),
        version: "1.2.3",
        commit: "abc1234",
        built_at: Some(1_797_897_600_000),
    }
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
