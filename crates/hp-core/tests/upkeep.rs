//! Copies of the database and newer versions of the program.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{TestCore, come_in, core_after, core_with_updates, free_port, test_core, ui_env};
use hp_core::{AfterQuit, NewVersion, UpdateSource, quit};
use hp_domain::command::{Caller, CommandBus as _, OperationOutcome, Reply};
use hp_domain::profile::EngineId;
use hp_engines::Packages;
use hp_platform::process::Process;
use minisign::KeyPair;
use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

async fn ends(core: &TestCore) -> Option<AfterQuit> {
    let signal = core.shutdown_signal();
    let ended = tokio::time::timeout(Duration::from_secs(20), signal.wait()).await;
    ended.unwrap();
    signal.after()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_brings_back_what_was() {
    let core = test_core().await;
    let new = |name: &str| json!({ "name": name, "engine": "aliasmode" });
    ask(&core, "profile_create", new("Old")).await;
    ask(&core, "backup_make", json!({})).await;
    let id = ask(&core, "profile_create", new("New")).await["profiles"][0]["id"].take();
    ask(&core, "profile_purge", json!({ "profile_ids": [id] })).await;
    let copies = ask(&core, "backup_list", json!({})).await;
    assert_eq!(
        (&copies[0]["kind"], &copies[0]["profiles"]),
        (&json!("daily"), &json!(1))
    );

    let gone = ui_env("backup_restore", json!({ "name": "daily/nobody.db" }));
    assert!(core.dispatch(gone).await.is_err());
    ask(
        &core,
        "backup_restore",
        json!({ "name": copies[0]["name"] }),
    )
    .await;
    assert_eq!(ends(&core).await, Some(AfterQuit::Restart));
    let TestCore {
        core,
        dir,
        keychain,
        ..
    } = core;
    drop(core);
    let core = core_after(dir, keychain).await;
    let list = ask(&core, "profile_list", json!({})).await;
    let names: Vec<_> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|card| &card["name"])
        .collect();
    assert_eq!(names, ["Old"]);
    // Nothing is lost for good: what was there before is a copy now.
    let copies = ask(&core, "backup_list", json!({})).await;
    let kinds: Vec<_> = copies
        .as_array()
        .unwrap()
        .iter()
        .map(|copy| &copy["kind"])
        .collect();
    assert_eq!(kinds, ["pre-restore", "daily"]);
    assert_eq!(copies[0]["profiles"], 2);
}

/// Names and contents of files.
type Shelf = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// A server with files, and whoever signs them.
struct Author {
    address: String,
    files: Shelf,
    /// So many bytes come along one connection, and then it breaks off.
    longest: Arc<AtomicUsize>,
    keys: KeyPair,
}

impl Author {
    async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let files: Shelf = Arc::default();
        let shelf = Arc::clone(&files);
        let longest = Arc::new(AtomicUsize::new(usize::MAX));
        let cut = Arc::clone(&longest);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = vec![0; 8192];
                let length = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..length]).to_lowercase();
                let from = request.split_once("range: bytes=");
                let from = from.and_then(|(_, rest)| rest.split('-').next()?.parse::<usize>().ok());
                let path = request.split(' ').nth(1).unwrap_or_default();
                let found = {
                    let shelf = shelf.lock().unwrap();
                    let mut files = shelf.iter();
                    files.find(|(name, _)| path == format!("/{name}")).cloned()
                };
                let mut status = if found.is_some() {
                    "200 OK".to_owned()
                } else {
                    "404 Not Found".to_owned()
                };
                let mut body = found.map_or_default(|(_, body)| body);
                if let Some(from) = from {
                    let whole = body.len();
                    let range = format!("Content-Range: bytes {from}-{}/{whole}", whole - 1);
                    status = format!("206 Partial Content\r\n{range}");
                    body.drain(..from);
                }
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                body.truncate(cut.load(Ordering::Relaxed));
                let _ = stream.write_all(&[head.as_bytes(), &body].concat()).await;
                let _ = stream.shutdown().await;
            }
        });
        Self {
            address,
            files,
            longest,
            keys: KeyPair::generate_unencrypted_keypair().unwrap(),
        }
    }

    fn put(&self, name: &str, content: &[u8]) {
        let mut files = self.files.lock().unwrap();
        files.retain(|(other, _)| other != name);
        files.push((name.to_owned(), content.to_vec()));
    }

    /// Signs a version whose package has this content. The list is for both systems, as it is
    /// in a release, and each has other packages.
    fn publish(&self, version: &str, package: &[u8], keys: &KeyPair) {
        let hash = Sha256::digest(package);
        let hash = hp_platform::digits::hex(&hash);
        let about = |name: &str| {
            json!({ "name": name, "url": format!("{}/{name}", self.address),
                    "size": package.len(), "sha256": hash })
        };
        let list = json!({
            "schema": 1, "product": "hiddenpool", "version": version,
            "released_at": "2026-12-22T12:00:00Z", "notes_url": "https://example.test/notes",
            "artifacts": {
                "windows-x64": {
                    "installer": about("setup.exe"), "portable": about("portable.zip"),
                },
                "macos-arm64": { "portable": about("portable.zip") },
            },
        });
        let list = list.to_string();
        let signature = minisign::sign(None, &keys.sk, Cursor::new(&list), None, None);
        self.put("update-manifest.json", list.as_bytes());
        let signature = signature.unwrap().into_string();
        self.put("update-manifest.json.minisig", signature.as_bytes());
        self.put("setup.exe", package);
        self.put("portable.zip", package);
    }

    fn source(&self) -> UpdateSource {
        UpdateSource {
            address: self.address.clone(),
            keys: vec![self.keys.pk.to_base64()],
        }
    }
}

/// A newer version as it is for this system: a program for the installer on Windows, the
/// program itself in an archive on a Mac.
fn package(content: &str) -> Vec<u8> {
    if cfg!(windows) {
        return content.as_bytes().to_vec();
    }
    archive("HiddenPool.app/Contents/MacOS/hiddenpool", content)
}

fn archive(name: &str, content: &str) -> Vec<u8> {
    let mut package = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    package.start_file(name, options).unwrap();
    package.write_all(content.as_bytes()).unwrap();
    package.finish().unwrap().into_inner()
}

/// What of the newer version is ready to take the place of this one.
async fn brought(core: &TestCore) -> PathBuf {
    match ends(core).await {
        Some(AfterQuit::Update {
            version,
            starts: true,
        }) => program_of(version),
        after => panic!("this follows: {after:?}"),
    }
}

fn program_of(version: NewVersion) -> PathBuf {
    match version {
        NewVersion::Installer(installer) if cfg!(windows) => installer,
        NewVersion::Files(folder) if !cfg!(windows) => folder.join("Contents/MacOS/hiddenpool"),
        version => panic!("it is not for this system: {version:?}"),
    }
}

async fn until(core: &TestCore, wanted: &str) -> Value {
    for _ in 0..500 {
        let state = ask(core, "update_status", json!({})).await;
        if state["state"] == wanted {
            return state;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let state = ask(core, "update_status", json!({})).await;
    panic!("{wanted} was wanted, it is {state}");
}

async fn open_profile(core: &TestCore) -> Value {
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join(hp_engines::ENGINES);
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    let new = json!({ "name": "Shop", "engine": "aliasmode" });
    let id = ask(core, "profile_create", new).await["profiles"][0]["id"].take();
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "wait_s": 30 });
    assert_eq!(
        ask(core, "profile_launch", launch).await[0]["state"],
        "running"
    );
    id
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_version_comes_when_the_browsers_are_closed() {
    let author = Author::new().await;
    let core = core_with_updates(author.source(), "uninstall.exe").await;
    let id = open_profile(&core).await;
    author.publish("0.0.1", &package("installer"), &author.keys);
    // The present one is newer.
    assert_eq!(
        ask(&core, "update_check", json!({})).await["state"],
        "fresh"
    );
    author.publish("99.0.0", &package("installer"), &author.keys);
    let found = ask(&core, "update_check", json!({})).await;
    assert_eq!(
        (&found["state"], &found["release"]["version"]),
        (&json!("available"), &json!("99.0.0"))
    );

    ask(&core, "update_install", json!({})).await;
    until(&core, "waiting").await;
    // The person needs the browser longer, and then changes their mind again.
    ask(&core, "update_cancel", json!({})).await;
    until(&core, "available").await;
    ask(&core, "update_install", json!({})).await;
    until(&core, "waiting").await;
    assert!(!core.shutdown_signal().is_triggered());
    ask(&core, "profile_stop", json!({ "profile_ids": [id] })).await;
    let program = brought(&core).await;
    assert_eq!(std::fs::read(&program).unwrap(), b"installer");
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = program.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "nobody can start it");
    }
    let copies = hp_store::copies(core.dir.path());
    assert_eq!(copies[0].kind.as_str(), "pre-update");
}

/// The person has agreed to it and closes the program with everything that is open. Whoever ends
/// their day like that would never get it.
#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_waits_comes_when_the_person_quits() {
    for (caller, keeps_browsers, comes) in [
        (Caller::Ui, false, true),
        // The computer goes, and nobody may write over the program now.
        (Caller::System, false, false),
        // The browsers stay, and they need this version.
        (Caller::Ui, true, false),
    ] {
        let author = Author::new().await;
        let core = core_with_updates(author.source(), "uninstall.exe").await;
        let keeps = json!({ "file": { "app": { "keep_browsers_on_exit": keeps_browsers } } });
        ask(&core, "settings_general_set", keeps).await;
        open_profile(&core).await;
        author.publish("99.0.0", &package("installer"), &author.keys);
        ask(&core, "update_check", json!({})).await;
        ask(&core, "update_install", json!({})).await;
        assert_eq!(until(&core, "waiting").await["needed_by"], "browsers");
        quit(&*core, core.shutdown_signal(), caller.clone()).await;
        let after = ends(&core).await;
        if comes {
            let Some(AfterQuit::Update {
                version,
                starts: false,
            }) = after
            else {
                panic!("this follows: {after:?}")
            };
            assert_eq!(std::fs::read(program_of(version)).unwrap(), b"installer");
            let copies = hp_store::copies(core.dir.path());
            assert_eq!(copies[0].kind.as_str(), "pre-update");
        } else {
            assert_eq!(after, None, "{caller:?}");
        }
        let left = std::fs::read(core.dir.path().join("run/state.json")).unwrap();
        let left: Value = serde_json::from_slice(&left).unwrap();
        let left = left["sessions"].as_array().unwrap();
        assert_eq!(left.len(), usize::from(keeps_browsers));
        for browser in left {
            let pid = browser["process"]["pid"].as_u64().unwrap();
            let browser = Process::open(pid.try_into().unwrap()).unwrap();
            browser.terminate().unwrap();
        }
    }
}

/// An agent goes from one profile to the next, and no browser is open in between.
#[tokio::test(flavor = "multi_thread")]
async fn a_newer_version_waits_for_an_agent_at_work() {
    let author = Author::new().await;
    let core = core_with_updates(author.source(), "uninstall.exe").await;
    let door = json!({ "db": { "mcp.port": free_port().await, "mcp.enabled": true } });
    ask(&core, "settings_general_set", door).await;
    let new = json!({ "name": "Claude Code" });
    let key = ask(&core, "agent_create", new).await["key"].take();
    let agent = come_in(&core, key.as_str().unwrap()).await.unwrap();
    author.publish("99.0.0", &package("installer"), &author.keys);
    ask(&core, "update_check", json!({})).await;
    let looks = CallToolRequestParams::new("profile_list");
    agent.call_tool(looks).await.unwrap();
    ask(&core, "update_install", json!({})).await;
    assert_eq!(until(&core, "waiting").await["needed_by"], "agents");
    // The person does not want to wait for it.
    let shut = json!({ "db": { "mcp.enabled": false } });
    ask(&core, "settings_general_set", shut).await;
    brought(&core).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_portable_copy_gets_its_files() {
    let author = Author::new().await;
    let core = core_with_updates(author.source(), "portable.flag").await;
    // What the present one has come from is not needed any more.
    assert!(!core.dir.path().join("updates").exists());
    let package = archive("HiddenPool/hiddenpool.exe", "new program");
    author.publish("99.0.0", &package, &author.keys);
    ask(&core, "update_check", json!({})).await;
    // Profiles are on their way into a file.
    let (export, _) = core.registry().start("test", &Caller::Ui).await.unwrap();
    ask(&core, "update_install", json!({})).await;
    until(&core, "waiting").await;
    assert!(!core.shutdown_signal().is_triggered());
    core.registry()
        .finish(export, OperationOutcome::Cancelled)
        .await;
    let Some(AfterQuit::Update {
        version: NewVersion::Files(folder),
        starts: true,
    }) = ends(&core).await
    else {
        panic!("nothing follows")
    };
    assert_eq!(
        std::fs::read(folder.join("hiddenpool.exe")).unwrap(),
        b"new program"
    );
}

/// Some proxies cut every connection that lasts.
#[tokio::test(flavor = "multi_thread")]
async fn a_newer_version_goes_on_from_where_its_way_broke_off() {
    let author = Author::new().await;
    let core = core_with_updates(author.source(), "uninstall.exe").await;
    let content: String = (0..9_999).map(|number| number.to_string()).collect();
    let package = package(&content);
    author.publish("99.0.0", &package, &author.keys);
    author
        .longest
        .store(package.len() / 2 + 1, Ordering::Relaxed);
    ask(&core, "update_check", json!({})).await;
    ask(&core, "update_install", json!({})).await;
    let program = brought(&core).await;
    assert_eq!(std::fs::read(program).unwrap(), content.as_bytes());
    let downloads = std::fs::read_dir(core.dir.path().join("downloads"));
    assert_eq!(downloads.unwrap().count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_the_author_has_signed_is_taken() {
    let author = Author::new().await;
    let core = core_with_updates(author.source(), "uninstall.exe").await;
    let nobody = ask(&core, "update_check", json!({})).await;
    assert_eq!(
        (&nobody["state"], &nobody["problem"]),
        (&json!("failed"), &json!("network"))
    );
    let stranger = KeyPair::generate_unencrypted_keypair().unwrap();
    author.publish("99.0.0", &package("installer"), &stranger);
    assert_eq!(
        ask(&core, "update_check", json!({})).await["problem"],
        "signature"
    );
    // The list is good, and the package is another one.
    author.publish("99.0.0", &package("installer"), &author.keys);
    assert_eq!(
        ask(&core, "update_check", json!({})).await["state"],
        "available"
    );
    author.put("setup.exe", b"imposter!");
    author.put("portable.zip", b"imposter!");
    ask(&core, "update_install", json!({})).await;
    let failed = until(&core, "failed").await;
    assert_eq!(
        (&failed["problem"], &failed["release"]["version"]),
        (&json!("damaged"), &json!("99.0.0"))
    );
    assert!(!core.shutdown_signal().is_triggered());

    // Skipped for good: only the person can bring it up again.
    ask(&core, "update_cancel", json!({ "skip": true })).await;
    let settings = ask(&core, "settings_general_get", json!({})).await;
    assert_eq!(settings["db"]["updates.skipped_version"], "99.0.0");
    until(&core, "fresh").await;
    assert_eq!(
        ask(&core, "update_check", json!({})).await["state"],
        "available"
    );
}

/// A look that nobody waits for any more must not stand in the way of the next one.
#[tokio::test(flavor = "multi_thread")]
async fn a_look_that_was_broken_off_can_be_repeated() {
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = UpdateSource {
        address: format!("http://{}", silent.local_addr().unwrap()),
        keys: vec!["key".to_owned()],
    };
    let core = core_with_updates(source, "uninstall.exe").await;
    let look = core.dispatch(ui_env("update_check", json!({})));
    let look = tokio::time::timeout(Duration::from_millis(300), look).await;
    assert!(look.is_err(), "nobody answers");
    until(&core, "unknown").await;
}

/// Whoever has built the program from the sources keeps it as it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_of_nobody_does_not_look_for_versions() {
    let core = test_core().await;
    assert_eq!(ask(&core, "update_check", json!({})).await["state"], "off");
}
