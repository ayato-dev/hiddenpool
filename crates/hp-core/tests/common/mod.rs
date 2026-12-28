#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions; each test file uses a different subset"
)]

use std::net::Ipv4Addr;
use std::ops::Deref;
use std::path::Path;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use hp_core::{
    AppEnv, Core, CoreDeps, DrawIcon, EngineIndex, SettingsService, TestHooks, UpdateSource,
};
use hp_domain::command::{Caller, Command, CommandBus, Envelope, Reply};
use hp_domain::event::CoreEvent;
use hp_domain::id::RequestId;
use hp_domain::identity::{Computer, Monitor, Os, OsFamily};
use hp_domain::settings::{FileSettings, Settings};
use hp_domain::{Clock as _, RouteId, SystemClock};
use hp_extensions::store::Stores;
use hp_fingerprint::sample::{Entry, bases};
use hp_net::world::Outside;
use hp_platform::paths::{AppMode, DataRoots};
use hp_platform::test_support::MemoryKeychain;
use hp_store::Store;
use rmcp::service::RunningService;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{RoleClient, ServiceExt as _};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::sync::broadcast;

/// Nobody answers there: a test never goes to the internet.
const NOBODY: &str = "http://127.0.0.1:1";

/// A core on a fresh database; the temporary directory lives as long as this value.
pub struct TestCore {
    pub core: Core,
    pub dir: TempDir,
    pub store: Store,
    pub keychain: Arc<MemoryKeychain>,
}

/// Where the computer of the tests goes online from.
pub const HOME: Entry = Entry {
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
            "checked_at": SystemClock.now_ms(), "exit": "known", "ip": ip,
            "datagrams": "yes",
        });
        let report = serde_json::from_value(report).unwrap();
        let routes = self.store.routes();
        routes.note_check(RouteId::DIRECT, report).await.unwrap();
        self.shows(ip).await;
    }

    /// Whoever leaves this computer without a proxy is seen under `ip`.
    pub async fn shows(&self, ip: Ipv4Addr) {
        let outside = Outside::with_a_site().await;
        outside.exits_at(ip).await;
        let folder = self
            .dir
            .path()
            .join("tor")
            .join(RouteId::DIRECT.to_string());
        std::fs::create_dir_all(&folder).unwrap();
        outside.tells(&folder.join("atlas"));
    }
}

/// Waits until somebody has asked for the program. Nobody gives it in a test.
pub async fn is_asked_for(core: &Core, program: &str) {
    for _ in 0..500 {
        let list = core.dispatch(ui_env("route_list", json!({}))).await;
        let Ok(Reply::Done(list)) = list else {
            panic!("no list of proxies: {list:?}");
        };
        let mut programs = list["programs"].as_array().unwrap().iter();
        let program = programs.find(|known| known["engine"] == program).unwrap();
        if program["state"] != "available" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("nobody has asked for {program}");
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
    put_base(dir.path(), &[HOME]);
    let around = Around {
        hooks,
        ..Around::default()
    };
    let core = start(dir, env, around).await;
    core.computer_is_at(HOME.ip).await;
    core
}

/// A core on a computer whose Windows has a proxy.
pub async fn core_with_system_proxy(read: fn() -> Option<String>) -> TestCore {
    let around = Around {
        system_proxy: read,
        ..Around::default()
    };
    start_anew(around).await
}

/// The same with the data of an earlier core.
pub async fn core_in_with_system_proxy(dir: TempDir, read: fn() -> Option<String>) -> TestCore {
    let around = Around {
        system_proxy: read,
        ..Around::default()
    };
    let env = portable_env(dir.path());
    start(dir, env, around).await
}

/// A core whose open profiles have these icons.
pub async fn core_with_icons(draw: DrawIcon) -> TestCore {
    let around = Around {
        draw_icon: draw,
        ..Around::default()
    };
    let core = start_anew(around).await;
    put_base(core.dir.path(), &[HOME]);
    core.computer_is_at(HOME.ip).await;
    core
}

/// A core that gets the base of addresses from `source`, on a computer that has this proxy.
pub async fn core_with_places(source: &str, system_proxy: fn() -> Option<String>) -> TestCore {
    let around = Around {
        places: source.to_owned(),
        system_proxy,
        ..Around::default()
    };
    start_anew(around).await
}

/// A program with the file `mark` beside it, which gets newer versions from there. On a Mac the
/// folder is the mark.
pub async fn core_with_updates(updates: UpdateSource, mark: &str) -> TestCore {
    let dir = tempfile::tempdir().unwrap();
    let place = dir.path().join(if cfg!(target_os = "macos") {
        "HiddenPool.app/Contents/MacOS"
    } else {
        "program"
    });
    std::fs::create_dir_all(&place).unwrap();
    if cfg!(target_os = "macos") {
        std::fs::write(place.with_file_name("Info.plist"), "").unwrap();
    }
    let mut env = portable_env(dir.path());
    let exe = place.join("program.exe");
    std::fs::copy(&env.exe, &exe).unwrap();
    std::fs::write(place.join(mark), "").unwrap();
    // This version has come as an update as well.
    std::fs::create_dir_all(dir.path().join("updates/1.2.3")).unwrap();
    env.exe = exe;
    let around = Around {
        updates,
        ..Around::default()
    };
    put_base(dir.path(), &[HOME]);
    let core = start(dir, env, around).await;
    core.computer_is_at(HOME.ip).await;
    core
}

/// A core that gets extensions from there.
pub async fn core_with_stores(stores: Stores) -> TestCore {
    let around = Around {
        stores,
        ..Around::default()
    };
    let core = start_anew(around).await;
    put_base(core.dir.path(), &[HOME]);
    core.computer_is_at(HOME.ip).await;
    core
}

/// A core that offers these ready extensions, on the data in `dir`.
pub async fn core_with_catalogue(dir: TempDir, stores: Stores, catalogue: Value) -> TestCore {
    let env = portable_env(dir.path());
    let around = Around {
        stores,
        catalogue: Some(catalogue),
        ..Around::default()
    };
    start(dir, env, around).await
}

/// A core that downloads the browsers of this list.
pub async fn core_with_index(index: EngineIndex) -> TestCore {
    let around = Around {
        index,
        ..Around::default()
    };
    let core = start_anew(around).await;
    put_base(core.dir.path(), &[HOME]);
    core.computer_is_at(HOME.ip).await;
    core
}

/// The next start of the program on the same computer.
pub async fn core_after(dir: TempDir, keychain: Arc<MemoryKeychain>) -> TestCore {
    let env = portable_env(dir.path());
    let around = Around {
        keychain,
        ..Around::default()
    };
    let core = start(dir, env, around).await;
    core.computer_is_at(HOME.ip).await;
    core
}

/// A core with the browsers installed in the folder `components`.
pub async fn core_with_real_browsers(components: &Path) -> TestCore {
    // Where a person has it: on a Mac browsers treat that place in a way of their own.
    let library = std::env::home_dir()
        .unwrap()
        .join("Library/Application Support");
    let dir = if cfg!(target_os = "macos") {
        tempfile::tempdir_in(library).unwrap()
    } else {
        tempfile::tempdir().unwrap()
    };
    let mut env = portable_env(dir.path());
    env.roots.components = components.to_path_buf();
    // The program itself, for those who ask the real internet.
    if let Some(exe) = std::env::var_os("HIDDENPOOL_EXE") {
        env.exe = exe.into();
    }
    let around = Around {
        index: EngineIndex::embedded().unwrap(),
        // A real browser sees the real monitor.
        computer: hp_platform::os::computer,
        are_browsers_unseen: std::env::var_os("HIDDENPOOL_HEADLESS").is_some(),
        // Grey, as large as the taskbar wants it. A Mac takes any file for an icon until it shows it.
        draw_icon: |_| Some(vec![128; 96 * 96 * 4]),
        ..Around::default()
    };
    start(dir, env, around).await
}

/// Everything around a core that a test may want to be different.
struct Around {
    hooks: TestHooks,
    places: String,
    stores: Stores,
    /// The list of ready extensions; the one of the program without it.
    catalogue: Option<Value>,
    updates: UpdateSource,
    index: EngineIndex,
    computer: fn() -> Computer,
    system_proxy: fn() -> Option<String>,
    keychain: Arc<MemoryKeychain>,
    are_browsers_unseen: bool,
    draw_icon: DrawIcon,
}

impl Default for Around {
    fn default() -> Self {
        Self {
            hooks: TestHooks::default(),
            places: NOBODY.to_owned(),
            stores: Stores {
                chrome: NOBODY.to_owned(),
                mozilla: NOBODY.to_owned(),
            },
            catalogue: None,
            updates: UpdateSource {
                address: NOBODY.to_owned(),
                keys: Vec::new(),
            },
            index: EngineIndex::sample().unwrap(),
            computer,
            system_proxy: || None,
            keychain: Arc::default(),
            are_browsers_unseen: false,
            draw_icon: |_| None,
        }
    }
}

async fn start_anew(around: Around) -> TestCore {
    let dir = tempfile::tempdir().unwrap();
    let env = portable_env(dir.path());
    start(dir, env, around).await
}

async fn start(dir: TempDir, env: AppEnv, around: Around) -> TestCore {
    let clock = Arc::new(SystemClock);
    let store = Store::open(dir.path(), clock.clone()).await.unwrap();
    let settings = SettingsService::new(
        store.settings(),
        dir.path().join("settings.toml"),
        FileSettings::default(),
        Settings::default(),
    );
    let mut deps = CoreDeps::new(
        store.clone(),
        clock,
        settings,
        env,
        around.index,
        around.computer,
        around.keychain.clone(),
    )
    .with_geo_source(&around.places)
    .with_stores(around.stores)
    .with_updates(around.updates)
    .alone()
    .with_system_proxy(around.system_proxy)
    .with_unseen_browsers(around.are_browsers_unseen)
    .with_icons(around.draw_icon)
    .with_hooks(around.hooks);
    if let Some(catalogue) = around.catalogue {
        deps = deps.with_catalogue(catalogue.to_string());
    }
    let core = Core::start(deps).unwrap();
    TestCore {
        core,
        dir,
        store,
        keychain: around.keychain,
    }
}

/// The door of agents opens a little later, so no other test may get the same one meanwhile. Systems
/// give connections theirs from 32768 on.
pub async fn free_port() -> u16 {
    static NEXT: LazyLock<AtomicU16> = LazyLock::new(|| {
        let ours = u16::try_from(std::process::id() % 10_000).unwrap();
        AtomicU16::new(20_000 + ours)
    });
    loop {
        let port = NEXT.fetch_add(1, Ordering::Relaxed);
        if TcpListener::bind(("127.0.0.1", port)).await.is_ok() {
            return port;
        }
    }
}

/// The agent with this `key` comes in. `None`: nobody lets it in.
pub async fn come_in(core: &Core, key: &str) -> Option<RunningService<RoleClient, ()>> {
    let list = core.dispatch(ui_env("agent_list", json!({}))).await;
    let Ok(Reply::Done(list)) = list else {
        panic!("{list:?}")
    };
    let address = format!("http://127.0.0.1:{}/mcp", list["port"]);
    let config = StreamableHttpClientTransportConfig::with_uri(address).auth_header(key);
    ().serve(StreamableHttpClientTransport::from_config(config))
        .await
        .ok()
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
        roots: DataRoots::new(data.to_path_buf(), AppMode::Portable),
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
