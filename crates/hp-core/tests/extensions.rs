//! Extensions on their way from a store into a browser, with made-up stores.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{TestCore, core_in, core_with_stores, test_core, ui_env};
use hp_core::TestHooks;
use hp_domain::command::{CommandBus as _, Reply};
use hp_domain::error::ErrorCode;
use hp_domain::profile::EngineId;
use hp_engines::Packages;
use hp_extensions::sample::{Author, zip};
use hp_extensions::store::Stores;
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

async fn refused(core: &TestCore, name: &str, params: Value) -> String {
    format!(
        "{:?}",
        core.dispatch(ui_env(name, params)).await.unwrap_err()
    )
}

/// Both stores in one. What they answer is found by a part of the address.
struct Shelf {
    address: String,
    answers: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    is_broken: Arc<AtomicBool>,
}

impl Shelf {
    async fn open() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let answers: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let is_broken = Arc::<AtomicBool>::default();
        let (shelf, broken) = (Arc::clone(&answers), Arc::clone(&is_broken));
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = vec![0; 8192];
                let length = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..length]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default();
                let answer = {
                    let shelf = shelf.lock().unwrap();
                    let found = shelf.iter().find(|(part, _)| path.contains(part.as_str()));
                    found.map(|(_, answer)| answer.clone())
                };
                let status = if broken.load(Ordering::Relaxed) {
                    "503 Service Unavailable"
                } else if answer.is_some() {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let body = answer.unwrap_or_default();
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
            answers,
            is_broken,
        }
    }

    fn stores(&self) -> Stores {
        Stores {
            chrome: format!("{}/crx", self.address),
            mozilla: format!("{}/addon/", self.address),
        }
    }

    fn put(&self, part: &str, answer: impl Into<Vec<u8>>) {
        let mut answers = self.answers.lock().unwrap();
        answers.insert(part.to_owned(), answer.into());
    }

    /// The add-on `notes` in this version.
    fn put_addon(&self, version: &str, permissions: &Value) {
        let manifest = json!({ "manifest_version": 2, "name": "Notes", "version": version,
            "permissions": permissions, "browser_specific_settings": { "gecko": {
            "id": "notes@example.com" } } });
        let package = zip(&[("manifest.json", &manifest.to_string())]);
        let hash = Sha256::digest(&package);
        let hash: Vec<String> = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        let page = json!({ "type": "extension", "slug": "notes", "guid": "notes@example.com",
            "current_version": { "version": version, "file": {
            "url": format!("{}/files/{version}.xpi", self.address),
            "hash": format!("sha256:{}", hash.concat()) } } });
        self.put("/addon/notes/", page.to_string());
        self.put(&format!("/files/{version}.xpi"), package);
    }
}

async fn library(core: &TestCore) -> Value {
    ask(core, "extension_list", json!({})).await
}

/// A profile of this browser that has these extensions.
async fn profile(core: &TestCore, engine: &str, extensions: Value) -> Value {
    let new = json!({ "name": "Shop", "engine": engine, "extensions": extensions });
    ask(core, "profile_create", new).await["profiles"][0]["id"].take()
}

fn unpacked(folder: &Path, version: &str) -> PathBuf {
    let manifest = json!({ "manifest_version": 3, "name": "Clock", "version": version });
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join("manifest.json"), manifest.to_string()).unwrap();
    folder.to_path_buf()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_addon_of_firefox_is_added_and_brought_up_to_date() {
    let shelf = Shelf::open().await;
    shelf.put_addon("1.0", &json!(["storage"]));
    let core = core_with_stores(shelf.stores()).await;
    let page = "https://addons.mozilla.org/ru/firefox/addon/notes/";
    let added = ask(&core, "extension_add", json!({ "source": page })).await;
    assert_eq!(
        (&added["name"]["first"], &added["origin"]),
        (&json!("Notes"), &json!("mozilla"))
    );

    // A version without new wishes is simply there.
    shelf.put_addon("1.1", &json!(["storage"]));
    let updates = ask(&core, "extension_check_updates", json!({})).await;
    assert_eq!(updates, json!({ "updated": 1, "waiting": 0 }));
    let list = library(&core).await;
    assert_eq!(list["extensions"][0]["version"], "1.1", "{list}");

    // One that wants more waits for a word.
    shelf.put_addon("2.0", &json!(["storage", "cookies"]));
    let updates = ask(&core, "extension_check_updates", json!({})).await;
    assert_eq!(updates, json!({ "updated": 0, "waiting": 1 }));
    let waits = library(&core).await["extensions"][0].take();
    assert_eq!(waits["version"], "1.1");
    let wants = json!({ "version": "2.0", "wants": { "permissions": ["cookies"], "sites": [] } });
    assert_eq!(waits["waiting"], wants);
    let id = json!({ "extension_id": waits["id"] });
    let accepted = ask(&core, "extension_accept_update", id).await;
    assert_eq!(
        (&accepted["version"], accepted.get("waiting")),
        (&json!("2.0"), None)
    );

    // A store in trouble says nothing about its extensions, and the person hears of it.
    shelf.is_broken.store(true, Ordering::Relaxed);
    let answer = refused(&core, "extension_check_updates", json!({})).await;
    assert!(answer.contains("extension_network"), "{answer}");
    let same = library(&core).await["extensions"][0].take();
    assert_eq!(same.get("problem"), None);
    shelf.is_broken.store(false, Ordering::Relaxed);

    // One that could lead the browser past its proxy never comes.
    shelf.put_addon("3.0", &json!(["proxy"]));
    ask(&core, "extension_check_updates", json!({})).await;
    let same = library(&core).await["extensions"][0].take();
    assert_eq!(
        (&same["version"], &same["problem"]),
        (&json!("2.0"), &json!("changes_proxy"))
    );

    let nowhere = json!({ "source": "https://addons.mozilla.org/firefox/addon/nobody/" });
    assert!(
        refused(&core, "extension_add", nowhere)
            .await
            .contains("extension_not_found")
    );
}

/// The folder of an extension in the library.
async fn files(core: &TestCore) -> PathBuf {
    let known = core.store.extensions().list().await.unwrap();
    let extensions = core.dir.path().join("extensions");
    extensions.join(known[0].folder.to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn an_extension_whose_files_are_gone_is_told_and_brought_again() {
    let shelf = Shelf::open().await;
    shelf.put_addon("1.0", &json!(["storage"]));
    let core = core_with_stores(shelf.stores()).await;
    let source = json!({ "source": "https://addons.mozilla.org/en-US/firefox/addon/notes/" });
    ask(&core, "extension_add", source).await;
    std::fs::remove_dir_all(files(&core).await).unwrap();
    let problem = async || library(&core).await["extensions"][0]["problem"].take();
    assert_eq!(problem().await, "unreadable");
    let brought = ask(&core, "extension_check_updates", json!({})).await;
    assert_eq!(brought["updated"], 1);
    assert_eq!(problem().await, Value::Null);
    assert!(files(&core).await.exists());
}

/// The person has not said yes to the newer version, and its files are gone as well.
#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_waits_for_the_person_is_brought_again_too() {
    let shelf = Shelf::open().await;
    shelf.put_addon("1.0", &json!(["storage"]));
    let core = core_with_stores(shelf.stores()).await;
    let source = json!({ "source": "https://addons.mozilla.org/en-US/firefox/addon/notes/" });
    let id = ask(&core, "extension_add", source).await["id"].take();
    shelf.put_addon("2.0", &json!(["storage", "tabs"]));
    let look = async || ask(&core, "extension_check_updates", json!({})).await["waiting"].take();
    assert_eq!(look().await, 1);
    let waits = async || {
        let known = core.store.extensions().list().await.unwrap().remove(0);
        let extensions = core.dir.path().join("extensions");
        extensions.join(known.waiting.unwrap().folder.to_string())
    };
    let first = waits().await;
    assert_eq!(look().await, 1);
    assert_eq!(waits().await, first, "it is there already");
    std::fs::remove_dir_all(files(&core).await).unwrap();
    std::fs::remove_dir_all(&first).unwrap();
    assert_eq!(look().await, 1);
    assert!(waits().await.exists());
    let accepted = json!({ "extension_id": id });
    let accepted = ask(&core, "extension_accept_update", accepted).await;
    assert_eq!(accepted["problem"], Value::Null);
}

/// A copy of the database may name files that were deleted since.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_tells_which_of_its_extensions_has_no_files() {
    let core = test_core().await;
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join(hp_engines::ENGINES);
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    let source = unpacked(&core.dir.path().join("work"), "1.0");
    let clock = ask(&core, "extension_add", json!({ "source": source })).await["id"].take();
    let id = profile(&core, "aliasmode", json!({ "added": [clock] })).await;
    std::fs::remove_dir_all(files(&core).await).unwrap();
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "wait_s": 30 });
    let opened = ask(&core, "profile_launch", launch).await[0].to_string();
    assert!(
        opened.contains("no_extension") && opened.contains("Clock"),
        "{opened}"
    );
}

/// Whoever puts the copy back finds everything it names.
#[tokio::test(flavor = "multi_thread")]
async fn the_files_a_backup_needs_stay() {
    let shelf = Shelf::open().await;
    shelf.put_addon("1.0", &json!(["storage"]));
    let core = core_with_stores(shelf.stores()).await;
    let source = json!({ "source": "https://addons.mozilla.org/en-US/firefox/addon/notes/" });
    ask(&core, "extension_add", source).await;
    let old = files(&core).await;
    ask(&core, "backup_make", json!({})).await;
    shelf.put_addon("2.0", &json!(["storage"]));
    ask(&core, "extension_check_updates", json!({})).await;
    let new = files(&core).await;
    let nobodys = old.with_file_name(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&nobodys).unwrap();
    let TestCore { dir, core, .. } = core;
    drop(core);
    let _core = core_in(dir, TestHooks::default()).await;
    while nobodys.exists() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(old != new && old.exists() && new.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_package_the_store_has_not_signed_is_not_from_the_store() {
    let shelf = Shelf::open().await;
    let core = core_with_stores(shelf.stores()).await;
    let manifest = r#"{ "manifest_version": 3, "name": "A", "version": "1" }"#;
    let author = Author::new();
    let package = author.crx(&zip(&[("manifest.json", manifest)]));
    shelf.put("/crx?response=redirect", package.clone());
    let source = json!({ "source": author.id().to_string() });
    let answer = refused(&core, "extension_add", source).await;
    assert!(answer.contains("extension_signature"), "{answer}");
    // The same file from the disk is the business of the person.
    let file = core.dir.path().join("a.crx");
    std::fs::write(&file, package).unwrap();
    let added = ask(&core, "extension_add", json!({ "source": file })).await;
    assert_eq!(added["browser_id"], author.id().to_string());
    for source in ["", "what is this", "https://example.com/a.crx"] {
        let answer = refused(&core, "extension_add", json!({ "source": source })).await;
        assert!(answer.contains("extension_unclear"), "{source}: {answer}");
    }
    assert_eq!(
        library(&core).await["extensions"].as_array().unwrap().len(),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sets_reach_the_browsers_and_follow_the_library() {
    let shelf = Shelf::open().await;
    let core = core_with_stores(shelf.stores()).await;
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join(hp_engines::ENGINES);
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    let work = core.dir.path().join("work");
    let add = async |name: &str| {
        let folder = unpacked(&work.join(name), "1.0");
        ask(&core, "extension_add", json!({ "source": folder })).await["id"].take()
    };
    let (clock, notes) = (add("clock").await, add("notes").await);
    let set = json!({ "name": "Daily", "extension_ids": [clock] });
    let set = ask(&core, "extension_set_create", set).await["id"].take();
    let again = refused(&core, "extension_set_create", json!({ "name": "daily" })).await;
    assert!(again.contains("name_taken"), "{again}");

    let id = profile(&core, "aliasmode", json!({ "sets": [set] })).await;
    let given = json!({ "profile_ids": [id], "add": [notes] });
    ask(&core, "profile_extensions", given).await;
    let folder = core.dir.path().join("profiles").join(id.as_str().unwrap());
    let runs = async || {
        let launch = json!({ "profile_ids": [id], "allow_direct": true });
        ask(&core, "profile_launch", launch).await;
        let args = folder.join("browser").join("args.txt");
        loop {
            let session = ask(&core, "session_list", json!({})).await[0].take();
            match session["state"].as_str() {
                Some("running") => return std::fs::read_to_string(args).unwrap(),
                Some("failed") => return session.to_string(),
                _ => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
    };
    let close = async || {
        let stop = json!({ "profile_ids": [id], "force": true });
        ask(&core, "profile_stop", stop).await;
        while ask(&core, "session_list", json!({})).await != json!([]) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let loaded = |args: &str| {
        let line = args
            .lines()
            .find_map(|arg| arg.strip_prefix("--load-extension="));
        line.map_or(0, |folders| {
            let folders = folders.split(',').map(PathBuf::from);
            folders
                .filter(|folder| folder.join("manifest.json").exists())
                .count()
        })
    };
    assert_eq!(loaded(&runs().await), 2);
    close().await;

    // A person may not want one of the set, and the library may lose another.
    let without = json!({ "profile_ids": [id], "remove": [clock] });
    ask(&core, "profile_extensions", without).await;
    assert_eq!(loaded(&runs().await), 1);
    close().await;
    ask(
        &core,
        "extension_delete",
        json!({ "extension_ids": [notes] }),
    )
    .await;
    let card = ask(&core, "profile_get", json!({ "profile_id": id })).await;
    assert_eq!(
        card["extensions"],
        json!({ "sets": [set], "removed": [clock] })
    );
    assert_eq!(loaded(&runs().await), 0);
    close().await;

    // One that the person has put there and that may change the proxy.
    let default = folder.join("browser").join("Default");
    let foreign = "b".repeat(32);
    let copy = Path::new(&foreign).join("1.0_0");
    std::fs::create_dir_all(default.join("Extensions").join(&copy)).unwrap();
    let settings = json!({ "extensions": { "settings": { foreign: { "location": 1, "path": copy,
        "manifest": { "name": "Free VPN", "permissions": ["proxy"] } } } } });
    std::fs::write(default.join("Secure Preferences"), settings.to_string()).unwrap();
    let asked = runs().await;
    assert!(
        asked.contains("foreign_extensions") && asked.contains("Free VPN"),
        "{asked}"
    );
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "remove_foreign": true });
    ask(&core, "profile_launch", launch).await;
    while ask(&core, "session_list", json!({})).await[0]["state"] != "running" {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    close().await;
    ask(&core, "extension_set_delete", json!({ "set_id": set })).await;
    let card = ask(&core, "profile_get", json!({ "profile_id": id })).await;
    assert_eq!(card["extensions"], json!({ "removed": [clock] }));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_set_that_is_deleted_meanwhile_is_not_changed() {
    let core = test_core().await;
    let new = json!({ "name": "Wallets", "extension_ids": [] });
    let set = ask(&core, "extension_set_create", new).await["id"].take();
    // Both are on their way to the database at the same time.
    let hold = core.store.hold_writer_for_test().await;
    let delete = json!({ "set_id": set });
    let delete = core.dispatch(ui_env("extension_set_delete", delete));
    let rename = json!({ "set_id": set, "name": "Shops" });
    let rename = core.dispatch(ui_env("extension_set_update", rename));
    let goes_on = async {
        while core.store.queued_for_test() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        hold.release().await;
    };
    let (deleted, renamed, ()) = tokio::join!(delete, rename, goes_on);
    deleted.unwrap();
    assert_eq!(renamed.unwrap_err().code, ErrorCode::ExtensionNotFound);
    let list = ask(&core, "extension_list", json!({})).await;
    assert_eq!(list["sets"], json!([]));
}
