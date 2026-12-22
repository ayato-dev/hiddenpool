//! Copies of the database and newer versions of the program.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::io::{Cursor, Write as _};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{TestCore, core_after, core_with_updates, test_core, ui_env};
use hp_core::{AfterQuit, UpdateSource};
use hp_domain::command::{CommandBus as _, Reply};
use hp_domain::profile::EngineId;
use hp_engines::Packages;
use minisign::KeyPair;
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

/// A server with files, and whoever signs them.
struct Author {
    address: String,
    files: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
    keys: KeyPair,
}

impl Author {
    async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let files: Arc<Mutex<Vec<(String, Vec<u8>)>>> = Arc::default();
        let shelf = Arc::clone(&files);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = vec![0; 8192];
                let length = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..length]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default();
                let found = {
                    let shelf = shelf.lock().unwrap();
                    let mut files = shelf.iter();
                    files.find(|(name, _)| path == format!("/{name}")).cloned()
                };
                let status = if found.is_some() {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let body = found.map(|(_, body)| body).unwrap_or_default();
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&[head.as_bytes(), &body].concat()).await;
                let _ = stream.shutdown().await;
            }
        });
        Self {
            address,
            files,
            keys: KeyPair::generate_unencrypted_keypair().unwrap(),
        }
    }

    fn put(&self, name: &str, content: &[u8]) {
        let mut files = self.files.lock().unwrap();
        files.retain(|(other, _)| other != name);
        files.push((name.to_owned(), content.to_vec()));
    }

    /// Signs a version whose package has this content.
    fn publish(&self, version: &str, package: &[u8], keys: &KeyPair) {
        let hash = Sha256::digest(package);
        let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        let about = |name: &str| {
            json!({ "name": name, "url": format!("{}/{name}", self.address),
                    "size": package.len(), "sha256": hash })
        };
        let list = json!({
            "schema": 1, "product": "hiddenpool", "version": version,
            "released_at": "2026-12-22T12:00:00Z", "notes_url": "https://example.test/notes",
            "artifacts": { "windows-x64": {
                "installer": about("setup.exe"), "portable": about("portable.zip"),
            } },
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

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_version_comes_when_the_browsers_are_closed() {
    let author = Author::new().await;
    let core = core_with_updates(author.source(), "uninstall.exe").await;
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join("engines");
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    author.publish("0.0.1", b"installer", &author.keys);
    // The present one is newer.
    assert_eq!(
        ask(&core, "update_check", json!({})).await["state"],
        "fresh"
    );
    author.publish("99.0.0", b"installer", &author.keys);
    let found = ask(&core, "update_check", json!({})).await;
    assert_eq!(
        (&found["state"], &found["release"]["version"]),
        (&json!("available"), &json!("99.0.0"))
    );

    let new = json!({ "name": "Shop", "engine": "aliasmode" });
    let id = ask(&core, "profile_create", new).await["profiles"][0]["id"].take();
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "wait_s": 30 });
    assert_eq!(
        ask(&core, "profile_launch", launch).await[0]["state"],
        "running"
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
    let Some(AfterQuit::Install(installer)) = ends(&core).await else {
        panic!("nothing follows")
    };
    assert_eq!(std::fs::read(installer).unwrap(), b"installer");
    let copies = hp_store::copies(core.dir.path());
    assert_eq!(copies[0].kind.as_str(), "pre-update");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_portable_copy_gets_its_files() {
    let author = Author::new().await;
    let core = core_with_updates(author.source(), "portable.flag").await;
    let mut package = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    package
        .start_file("HiddenPool/hiddenpool.exe", options)
        .unwrap();
    package.write_all(b"new program").unwrap();
    let package = package.finish().unwrap().into_inner();
    author.publish("99.0.0", &package, &author.keys);
    ask(&core, "update_check", json!({})).await;
    ask(&core, "update_install", json!({})).await;
    let Some(AfterQuit::Replace(folder)) = ends(&core).await else {
        panic!("nothing follows")
    };
    assert_eq!(
        std::fs::read(folder.join("hiddenpool.exe")).unwrap(),
        b"new program"
    );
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
    author.publish("99.0.0", b"installer", &stranger);
    assert_eq!(
        ask(&core, "update_check", json!({})).await["problem"],
        "signature"
    );
    // The list is good, and the package is another one.
    author.publish("99.0.0", b"installer", &author.keys);
    assert_eq!(
        ask(&core, "update_check", json!({})).await["state"],
        "available"
    );
    author.put("setup.exe", b"imposter!");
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

/// Whoever has built the program from the sources keeps it as it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_of_nobody_does_not_look_for_versions() {
    let core = test_core().await;
    assert_eq!(ask(&core, "update_check", json!({})).await["state"], "off");
}
