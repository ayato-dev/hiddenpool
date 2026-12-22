#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions; each test file uses a different subset"
)]

use std::net::Ipv4Addr;
use std::ops::Deref;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use hp_core::{AppEnv, Core, CoreDeps, EngineIndex, SettingsService, TestHooks};
use hp_domain::command::{Caller, Command, CommandBus, Envelope};
use hp_domain::event::CoreEvent;
use hp_domain::id::RequestId;
use hp_domain::identity::{Computer, Monitor, Os, OsFamily};
use hp_domain::settings::{FileSettings, Settings};
use hp_domain::{Clock as _, RouteId, SystemClock};
use hp_fingerprint::sample::{Entry, bases};
use hp_platform::paths::{AppMode, DataRoots};
use hp_platform::test_support::MemoryKeychain;
use hp_store::Store;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::broadcast;

/// Nobody answers there: a test never goes to the internet.
const NOBODY: &str = "http://127.0.0.1:1";

/// A core on a fresh database; the temporary directory lives as long as this value.
pub struct TestCore {
    pub core: Core,
    pub dir: TempDir,
    pub store: Store,
}

/// Where the computer of the tests goes online from.
const HOME: Entry = Entry {
    ip: Ipv4Addr::new(198, 51, 100, 200),
    country: "DE",
    city: "Berlin",
    point: (13.4, 52.52),
    network: "Example Net",
};

/// Puts a base of places into the data in `dir`. It is of a month long gone: the core asks for
/// a newer one, and nobody answers.
pub fn put_base(dir: &Path, entries: &[Entry]) {
    let folder = dir.join("geo");
    std::fs::create_dir_all(&folder).unwrap();
    let (cities, networks) = bases(entries);
    std::fs::write(folder.join("dbip-city-lite-2020-01.mmdb"), cities).unwrap();
    std::fs::write(folder.join("dbip-asn-lite-2020-01.mmdb"), networks).unwrap();
}

impl TestCore {
    /// This computer goes online from there, with a VPN of its own perhaps. Nobody asks the
    /// real network about it then.
    pub async fn computer_is_at(&self, ip: Ipv4Addr) {
        let report = json!({
            // Long enough ahead to be fresh in a slow test.
            "checked_at": SystemClock.now_ms() + 600_000, "exit": "known", "ip": ip,
            "datagrams": "yes",
        });
        let report = serde_json::from_value(report).unwrap();
        let routes = self.store.routes();
        routes.note_check(RouteId::DIRECT, report).await.unwrap();
    }
}

impl Deref for TestCore {
    type Target = Core;

    fn deref(&self) -> &Core {
        &self.core
    }
}

pub async fn build_core(hooks: TestHooks) -> TestCore {
    core_in(tempfile::tempdir().unwrap(), hooks).await
}

/// A core on the data of an earlier one.
pub async fn core_in(dir: TempDir, hooks: TestHooks) -> TestCore {
    let env = portable_env(dir.path());
    core_with(dir, env, hooks).await
}

pub async fn core_with(dir: TempDir, env: AppEnv, hooks: TestHooks) -> TestCore {
    let index = EngineIndex::sample().unwrap();
    put_base(dir.path(), &[HOME]);
    let core = start(dir, env, hooks, NOBODY, index, computer, || None).await;
    core.computer_is_at(HOME.ip).await;
    core
}

/// A core on a computer whose Windows has a proxy.
pub async fn core_with_system_proxy(read: fn() -> Option<String>) -> TestCore {
    let dir = tempfile::tempdir().unwrap();
    let env = portable_env(dir.path());
    let index = EngineIndex::sample().unwrap();
    start(
        dir,
        env,
        TestHooks::default(),
        NOBODY,
        index,
        computer,
        read,
    )
    .await
}

/// A core that gets the base of addresses from `source`.
pub async fn core_with_places(source: &str) -> TestCore {
    let dir = tempfile::tempdir().unwrap();
    let env = portable_env(dir.path());
    let index = EngineIndex::sample().unwrap();
    start(
        dir,
        env,
        TestHooks::default(),
        source,
        index,
        computer,
        || None,
    )
    .await
}

/// A core with the browsers installed in the folder `components`.
pub async fn core_with_real_browsers(components: &Path) -> TestCore {
    let dir = tempfile::tempdir().unwrap();
    let mut env = portable_env(dir.path());
    env.roots.components = components.to_path_buf();
    // The program itself, for those who ask the real internet.
    if let Some(exe) = std::env::var_os("HIDDENPOOL_EXE") {
        env.exe = exe.into();
    }
    let index = EngineIndex::embedded().unwrap();
    // A real browser sees the real monitor.
    let real = hp_platform::os::computer;
    start(dir, env, TestHooks::default(), NOBODY, index, real, || None).await
}

async fn start(
    dir: TempDir,
    env: AppEnv,
    hooks: TestHooks,
    places: &str,
    index: EngineIndex,
    computer: fn() -> Computer,
    system_proxy: fn() -> Option<String>,
) -> TestCore {
    let clock = Arc::new(SystemClock);
    let store = Store::open(dir.path(), clock.clone()).await.unwrap();
    let settings = SettingsService::new(
        store.settings(),
        dir.path().join("settings.toml"),
        FileSettings::default(),
        Settings::default(),
    );
    let deps = CoreDeps::new(
        store.clone(),
        clock,
        settings,
        env,
        index,
        computer,
        Arc::new(MemoryKeychain::default()),
    )
    .with_geo_source(places)
    .alone()
    .with_system_proxy(system_proxy)
    .with_hooks(hooks);
    let core = Core::start(deps).unwrap();
    TestCore { core, dir, store }
}

/// The same computer in every test.
/// Cores of the computer of the tests; whoever changes them has a test file of its own.
pub static CORES: AtomicU16 = AtomicU16::new(16);

pub fn computer() -> Computer {
    Computer {
        os: Os {
            family: OsFamily::Windows,
            version: "11".to_owned(),
        },
        cores: CORES.load(Ordering::Relaxed),
        memory_gb: Some(32),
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
        // The made-up browser is a network process as well, as the program itself is.
        exe: env!("CARGO_BIN_EXE_fake-browser").into(),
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
