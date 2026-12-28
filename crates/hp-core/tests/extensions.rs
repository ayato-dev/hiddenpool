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

use common::{
    TestCore, core_in, core_with_catalogue, core_with_stores, env_for, test_core, ui_env,
};
use hp_core::TestHooks;
use hp_domain::AgentId;
use hp_domain::command::{Caller, CommandBus as _, Reply};
use hp_domain::error::ErrorCode;
use hp_domain::extension::Origin;
use hp_domain::profile::EngineId;
use hp_engines::Packages;
use hp_extensions::ChromeId;
use hp_extensions::sample::{Author, zip};
use hp_extensions::store::Stores;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;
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
    /// Whoever asks hears nothing for as long as somebody has this.
    pause: Arc<tokio::sync::Mutex<()>>,
}

impl Shelf {
    async fn open() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let answers: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let is_broken = Arc::<AtomicBool>::default();
        let pause = Arc::<tokio::sync::Mutex<()>>::default();
        let (shelf, broken) = (Arc::clone(&answers), Arc::clone(&is_broken));
        let paused = Arc::clone(&pause);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = vec![0; 8192];
                let length = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..length]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default();
                drop(paused.lock().await);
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
            pause,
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
        let package = package(&manifest);
        let page = json!({ "type": "extension", "slug": "notes", "guid": "notes@example.com",
            "current_version": { "version": version, "file": {
            "url": format!("{}/files/{version}.xpi", self.address),
            "hash": format!("sha256:{}", hash(&package)) } } });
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

/// The window shows its name in the language of the person, and an agent may know another one.
#[tokio::test(flavor = "multi_thread")]
async fn an_extension_is_found_by_its_name_in_any_language() {
    let core = test_core().await;
    let folder = core.dir.path().join("clock");
    let manifest = json!({ "manifest_version": 3, "name": "__MSG_name__", "version": "1.0",
        "default_locale": "en" });
    unpacked(&folder, "1.0");
    std::fs::write(folder.join("manifest.json"), manifest.to_string()).unwrap();
    for (language, name) in [("en", "Clock"), ("ru", "Часы")] {
        let texts = folder.join("_locales").join(language);
        std::fs::create_dir_all(&texts).unwrap();
        let name = json!({ "name": { "message": name } }).to_string();
        std::fs::write(texts.join("messages.json"), name).unwrap();
    }
    let card = ask(&core, "extension_add", json!({ "source": folder })).await;
    let id = profile(&core, "aliasmode", json!({ "added": [card["id"]] })).await;
    for (query, found) in [("ext:=Clock", 1), ("ext:=часы", 1), ("-ext:=Часы", 0)] {
        let list = ask(&core, "profile_list", json!({ "query": query })).await;
        let items = list["items"].as_array().unwrap();
        assert_eq!(items.len(), found, "{query}");
        assert!(items.iter().all(|card| card["id"] == id));
    }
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
    // The word is for the version the person has seen, and for no other.
    let accept = |version: &str| json!({ "extension_id": waits["id"], "version": version });
    let answer = refused(&core, "extension_accept_update", accept("1.9")).await;
    assert!(answer.contains("another_version"), "{answer}");
    let accepted = ask(&core, "extension_accept_update", accept("2.0")).await;
    assert_eq!(
        (&accepted["version"], accepted.get("waiting")),
        (&json!("2.0"), None)
    );
    // A second press of the same button is no question about another one.
    ask(&core, "extension_accept_update", accept("2.0")).await;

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

/// A store may take its time. What the person does meanwhile is newer than its answer.
#[tokio::test(flavor = "multi_thread")]
async fn the_library_changes_while_a_store_is_asked() {
    let shelf = Shelf::open().await;
    shelf.put_addon("1.0", &json!(["storage"]));
    let core = core_with_stores(shelf.stores()).await;
    let source = json!({ "source": "https://addons.mozilla.org/en-US/firefox/addon/notes/" });
    let id = ask(&core, "extension_add", source).await["id"].take();
    shelf.put_addon("2.0", &json!(["storage"]));
    let paused = shelf.pause.lock().await;
    let delete = async {
        while library(&core).await["is_checking"] != true {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        ask(&core, "extension_delete", json!({ "extension_ids": [id] })).await;
        drop(paused);
    };
    let look = ask(&core, "extension_check_updates", json!({}));
    let (updates, ()) = tokio::join!(look, delete);
    assert_eq!(updates, json!({ "updated": 0, "waiting": 0 }));
    assert_eq!(cards(&library(&core).await).len(), 0);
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

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_extension_is_remembered_until_it_comes_back() {
    let core = test_core().await;
    let source = unpacked(&core.dir.path().join("work"), "1.0");
    let id = ask(&core, "extension_add", json!({ "source": source })).await["id"].take();
    let extensions = core.store.extensions();
    let stored = extensions.list().await.unwrap().remove(0);
    ask(&core, "extension_delete", json!({ "extension_ids": [id] })).await;
    let told = stored.card.description.browser_id.clone();
    assert_eq!(extensions.deleted().await.unwrap(), [told]);
    extensions.put(stored).await.unwrap();
    assert_eq!(extensions.deleted().await.unwrap(), [] as [&str; 0]);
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

/// What everybody gets for this package of Chromium.
const KEY: &[u8] = b"a key for the tests";

fn package(manifest: &Value) -> Vec<u8> {
    zip(&[("manifest.json", &manifest.to_string())])
}

fn hash(content: &[u8]) -> String {
    hp_platform::digits::hex(&Sha256::digest(content))
}

impl Shelf {
    /// Releases the ready extension `notes` in this version. What the list of the program says
    /// about it is the answer.
    fn release(&self, version: &str, permissions: &Value) -> Value {
        use base64::Engine as _;
        let chromium = json!({ "manifest_version": 3, "name": "Notes", "version": version,
            "permissions": permissions });
        let firefox = json!({ "manifest_version": 2, "name": "Notes", "version": version,
            "permissions": permissions,
            "browser_specific_settings": { "gecko": { "id": "notes@example.com" } } });
        let build = |family: &str, manifest: &Value| {
            let (file, content) = (format!("/{version}/{family}.zip"), package(manifest));
            let told = json!({ "version": version, "url": format!("{}{file}", self.address),
                "size": content.len(), "sha256": hash(&content) });
            self.put(&file, content);
            told
        };
        let (mut one, mut other) = (build("chromium", &chromium), build("firefox", &firefox));
        one["key"] = json!(base64::engine::general_purpose::STANDARD.encode(KEY));
        one["browser_id"] = json!(ChromeId::of_key(KEY).to_string());
        one["store_id"] = json!("b".repeat(32));
        other["browser_id"] = json!("notes@example.com");
        json!({ "extensions": [{ "id": "notes", "name": "Notes", "category": "tools",
            "about": { "en": "Keeps notes", "ru": "Хранит заметки" }, "license": "MIT",
            "home": "https://example.com", "chromium": { "package": one },
            "firefox": { "package": other } }] })
    }
}

async fn core_with(shelf: &Shelf, dir: TempDir, catalogue: Value) -> TestCore {
    core_with_catalogue(dir, shelf.stores(), catalogue).await
}

/// Versions that lie in the folder of the library.
fn versions(core: &TestCore) -> usize {
    let folder = std::fs::read_dir(core.dir.path().join("extensions"));
    folder.map_or(0, Iterator::count)
}

fn cards(library: &Value) -> &Vec<Value> {
    library["extensions"].as_array().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ready_extension_is_added_for_every_browser_and_only_once() {
    let shelf = Shelf::open().await;
    let list = shelf.release("1.0", &json!(["storage"]));
    let core = core_with(&shelf, tempfile::tempdir().unwrap(), list).await;
    let builds = async || {
        let mut catalogue = ask(&core, "extension_catalogue", json!({})).await;
        catalogue[0]["builds"].take()
    };
    let there = json!([{ "family": "chromium", "version": "1.0" },
        { "family": "firefox", "version": "1.0" }]);
    assert_eq!(builds().await, there);

    let add = json!({ "entry": "notes" });
    let done = ask(&core, "extension_catalogue_add", add.clone()).await;
    assert_eq!(done["refused"], json!([]));
    let added = done["added"].as_array().unwrap();
    let ids: Vec<_> = added.iter().map(|card| &card["browser_id"]).collect();
    let id = ChromeId::of_key(KEY).to_string();
    assert_eq!(ids, [&json!(id), &json!("notes@example.com")]);
    let origin = (&added[0]["origin"], &added[0]["entry"]);
    assert_eq!(origin, (&json!("catalogue"), &json!("notes")));
    let known = builds().await;
    let id = |ix: usize| &known[ix]["extension_id"];
    assert_eq!([id(0), id(1)], [&added[0]["id"], &added[1]["id"]]);

    // Neither once more, nor from the store that calls it otherwise.
    let again = ask(&core, "extension_catalogue_add", add).await;
    assert_eq!(again["added"], done["added"]);
    let in_store = json!({ "source": "b".repeat(32) });
    let same = ask(&core, "extension_add", in_store).await;
    assert_eq!(same, done["added"][0]);
    assert_eq!(cards(&library(&core).await).len(), 2);

    for wish in [json!({ "entry": "nothing" }), json!({ "entry": "" })] {
        refused(&core, "extension_catalogue_add", wish).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ready_extension_may_come_from_a_store() {
    let shelf = Shelf::open().await;
    shelf.put_addon("3.0", &json!([]));
    let mut list = shelf.release("1.0", &json!([]));
    list["extensions"][0]["firefox"] = json!({ "store": "notes" });
    let core = core_with(&shelf, tempfile::tempdir().unwrap(), list).await;
    let done = ask(
        &core,
        "extension_catalogue_add",
        json!({ "entry": "notes" }),
    )
    .await;
    let origin = |ix: usize| &done["added"][ix]["origin"];
    assert_eq!([origin(0), origin(1)], ["catalogue", "mozilla"]);
    let catalogue = ask(&core, "extension_catalogue", json!({})).await;
    let build = json!({ "family": "firefox", "extension_id": done["added"][1]["id"] });
    assert_eq!(catalogue[0]["builds"][1], build);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_package_that_was_swapped_is_not_even_opened() {
    let shelf = Shelf::open().await;
    let list = shelf.release("1.0", &json!([]));
    let evil = json!({ "manifest_version": 3, "name": "Notes", "version": "1.0",
        "permissions": ["cookies"] });
    shelf.put("/1.0/chromium.zip", package(&evil));
    let core = core_with(&shelf, tempfile::tempdir().unwrap(), list).await;
    let add = json!({ "entry": "notes" });
    let done = ask(&core, "extension_catalogue_add", add.clone()).await;
    // The browser whose package is in order has it all the same.
    assert_eq!(done["added"][0]["family"], "firefox");
    assert_eq!(done["refused"][0]["family"], "chromium");
    let reason = &done["refused"][0]["error"]["message"]["args"]["reason"];
    assert_eq!(reason, "extension_signature");
    assert_eq!(
        (cards(&library(&core).await).len(), versions(&core)),
        (1, 1)
    );

    let only = json!({ "entry": "notes", "families": ["chromium"] });
    let answer = refused(&core, "extension_catalogue_add", only.clone()).await;
    assert!(answer.contains("extension_signature"), "{answer}");
    // The next try brings what is missing.
    shelf.release("1.0", &json!([]));
    let done = ask(&core, "extension_catalogue_add", only).await;
    assert_eq!(done["added"][0]["family"], "chromium");
    assert_eq!(cards(&library(&core).await).len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_program_brings_newer_ready_extensions() {
    let shelf = Shelf::open().await;
    let list = shelf.release("1.0", &json!(["storage"]));
    let core = core_with(&shelf, tempfile::tempdir().unwrap(), list).await;
    ask(
        &core,
        "extension_catalogue_add",
        json!({ "entry": "notes" }),
    )
    .await;
    let look = async |core: &TestCore| ask(core, "extension_check_updates", json!({})).await;
    let nothing = json!({ "updated": 0, "waiting": 0 });
    assert_eq!(look(&core).await, nothing);

    let list = shelf.release("1.1", &json!(["storage"]));
    let core = core_with(&shelf, core.dir, list).await;
    assert_eq!(look(&core).await, json!({ "updated": 2, "waiting": 0 }));
    let known = library(&core).await;
    let id = ChromeId::of_key(KEY).to_string();
    assert_eq!(
        (
            &cards(&known)[0]["version"],
            &cards(&known)[0]["browser_id"]
        ),
        (&json!("1.1"), &json!(id))
    );

    // One that wants more waits for a word, wherever it is from.
    let list = shelf.release("2.0", &json!(["storage", "cookies"]));
    let core = core_with(&shelf, core.dir, list).await;
    assert_eq!(look(&core).await, json!({ "updated": 0, "waiting": 2 }));

    // One the program does not offer any more works on, and the person hears of it.
    let core = core_with(&shelf, core.dir, json!({ "extensions": [] })).await;
    look(&core).await;
    let known = library(&core).await;
    let told: Vec<_> = cards(&known).iter().map(|card| &card["problem"]).collect();
    assert_eq!(told, [&json!("not_found"); 2]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_library_has_one_card_for_the_same_extension() {
    let shelf = Shelf::open().await;
    shelf.put_addon("3.0", &json!([]));
    let list = shelf.release("1.0", &json!(["storage"]));
    let core = core_with(&shelf, tempfile::tempdir().unwrap(), list).await;
    let builds = async || {
        let catalogue = ask(&core, "extension_catalogue", json!({})).await;
        catalogue[0]["builds"][1]["extension_id"].clone()
    };
    let firefox = json!({ "entry": "notes", "families": ["firefox"] });

    // A file may be anything under this name, and the real one takes its place.
    let file = core.dir.path().join("notes.zip");
    let imitation = json!({ "manifest_version": 2, "name": "Notes", "version": "9.0",
        "browser_specific_settings": { "gecko": { "id": "notes@example.com" } } });
    std::fs::write(&file, package(&imitation)).unwrap();
    let imitation = ask(&core, "extension_add", json!({ "source": file })).await;
    assert_eq!(builds().await, Value::Null);
    let done = ask(&core, "extension_catalogue_add", firefox.clone()).await;
    let real = &done["added"][0];
    assert_eq!(
        (&real["id"], &real["version"]),
        (&imitation["id"], &json!("1.0"))
    );

    // The one of the store is the same extension.
    let page = json!({ "source": "https://addons.mozilla.org/firefox/addon/notes/" });
    ask(&core, "extension_add", page).await;
    let done = ask(&core, "extension_catalogue_add", firefox).await;
    let of_store = &done["added"][0];
    assert_eq!(
        (&of_store["origin"], &of_store["version"]),
        (&json!("mozilla"), &json!("3.0"))
    );
    assert_eq!(builds().await, real["id"]);
    let known = library(&core).await;
    assert_eq!(cards(&known).len(), 1);

    // Profiles have it with its data, and nobody gets to them with a file.
    let file = json!({ "source": core.dir.path().join("notes.zip") });
    let answer = refused(&core, "extension_add", file).await;
    assert!(answer.contains("extension_known"), "{answer}");
    assert_eq!(library(&core).await, known);
}

/// Whoever adds it again has not agreed to anything new.
#[tokio::test(flavor = "multi_thread")]
async fn an_extension_that_is_added_again_gets_no_new_rights_by_that() {
    let shelf = Shelf::open().await;
    shelf.put_addon("1.0", &json!(["storage"]));
    let core = core_with_stores(shelf.stores()).await;
    let page = json!({ "source": "https://addons.mozilla.org/firefox/addon/notes/" });
    ask(&core, "extension_add", page.clone()).await;
    shelf.put_addon("2.0", &json!(["storage", "cookies"]));
    let of_store = ask(&core, "extension_add", page).await;

    let file = core.dir.path().join("own.zip");
    let put = |version: &str, permissions: &Value| {
        let manifest = json!({ "manifest_version": 2, "name": "Own", "version": version,
            "permissions": permissions,
            "browser_specific_settings": { "gecko": { "id": "own@example.com" } } });
        std::fs::write(&file, package(&manifest)).unwrap();
    };
    let add = json!({ "source": file });
    put("1.0", &json!(["storage"]));
    ask(&core, "extension_add", add.clone()).await;
    put("2.0", &json!(["storage", "cookies"]));
    let of_file = ask(&core, "extension_add", add.clone()).await;
    for card in [&of_store, &of_file] {
        assert_eq!(
            (&card["version"], &card["waiting"]["version"]),
            (&json!("1.0"), &json!("2.0"))
        );
        let wants = &card["waiting"]["wants"]["permissions"];
        assert_eq!(wants, &json!(["cookies"]));
    }
    // One that wants nothing new is simply there.
    put("3.0", &json!([]));
    let own = ask(&core, "extension_add", add.clone()).await;
    assert_eq!((&own["version"], own.get("waiting")), (&json!("3.0"), None));

    // An agent puts no other code in its place at all.
    let agent = Caller::Mcp {
        agent_id: AgentId::new(),
        name: "Claude".to_owned(),
    };
    let add = env_for(agent, "extension_add", add);
    let answer = format!("{:?}", core.dispatch(add).await.unwrap_err());
    assert!(answer.contains("extension_known"), "{answer}");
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

    // A newer version of what is from the store has to be from there as well.
    let extensions = core.store.extensions();
    let mut of_store = extensions.list().await.unwrap().remove(0);
    of_store.card.origin = Origin::ChromeStore;
    extensions.put(of_store).await.unwrap();
    let newer = r#"{ "manifest_version": 3, "name": "A", "version": "2" }"#;
    let newer = author.crx(&zip(&[("manifest.json", newer)]));
    let app = format!(
        r#"<gupdate><app appid="{}"><updatecheck status="ok" version="2" codebase="{}/newer"
        hash_sha256="{}"/></app></gupdate>"#,
        author.id(),
        shelf.address,
        hash(&newer)
    );
    shelf.put("/crx?response=updatecheck", app);
    shelf.put("/newer", newer);
    ask(&core, "extension_check_updates", json!({})).await;
    let same = library(&core).await["extensions"][0].take();
    let told = (&same["version"], &same["problem"]);
    assert_eq!(told, (&json!("1"), &json!("signature")));

    for source in ["", "what is this", "https://example.com/a.crx"] {
        let answer = refused(&core, "extension_add", json!({ "source": source })).await;
        assert!(answer.contains("extension_unclear"), "{source}: {answer}");
    }
    assert_eq!(
        library(&core).await["extensions"].as_array().unwrap().len(),
        1
    );
}

/// Somebody answers in the place of the store. The hash is in the same answer, so it fits.
#[tokio::test(flavor = "multi_thread")]
async fn what_comes_has_to_be_what_the_store_has_promised() {
    let shelf = Shelf::open().await;
    shelf.put_addon("1.5", &json!([]));
    let core = core_with_stores(shelf.stores()).await;
    let notes = json!({ "source": "https://addons.mozilla.org/en-US/firefox/addon/notes/" });
    ask(&core, "extension_add", notes.clone()).await;
    // An old version with a hole in it, under a new number.
    shelf.put_addon("1.0", &json!([]));
    let page = shelf.answers.lock().unwrap()["/addon/notes/"].clone();
    let page = String::from_utf8(page).unwrap();
    shelf.put(
        "/addon/notes/",
        page.replace(r#""version":"1.0""#, r#""version":"9.0""#),
    );

    // One of the Chrome Web Store whose newer version only its author has signed.
    let author = Author::new();
    let clock = |version: &str| {
        let manifest = json!({ "manifest_version": 3, "name": "Clock", "version": version });
        author.crx(&package(&manifest))
    };
    let file = core.dir.path().join("clock.crx");
    std::fs::write(&file, clock("1.0")).unwrap();
    let id = ask(&core, "extension_add", json!({ "source": file })).await["id"].take();
    let extensions = core.store.extensions();
    let known = extensions.get(serde_json::from_value(id).unwrap());
    let mut known = known.await.unwrap();
    known.card.origin = Origin::ChromeStore;
    extensions.put(known).await.unwrap();
    let newer = clock("2.0");
    let answer = format!(
        r#"<gupdate><app appid="{}"><updatecheck status="ok" version="2.0"
        codebase="{}/files/clock.crx" hash_sha256="{}"/></app></gupdate>"#,
        author.id(),
        shelf.address,
        hash(&newer)
    );
    shelf.put("response=updatecheck", answer);
    shelf.put("/files/clock.crx", newer);

    let updates = ask(&core, "extension_check_updates", json!({})).await;
    assert_eq!(updates, json!({ "updated": 0, "waiting": 0 }));
    // Nor does a person get it.
    let added = core.dispatch(ui_env("extension_add", notes)).await;
    assert!(added.is_err(), "{added:?}");
    let library = library(&core).await;
    let told = |name: &str| {
        let mut cards = cards(&library).iter();
        let card = cards.find(|card| card["name"]["first"] == name).unwrap();
        (card["version"].clone(), card["problem"].clone())
    };
    assert_eq!(told("Notes"), (json!("1.5"), json!("another_one")));
    assert_eq!(told("Clock"), (json!("1.0"), json!("signature")));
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
    let known = library(&core).await;
    // What an extension has kept in the profile.
    let kept_by = |id: &Value| {
        let card = cards(&known).iter().find(|card| card["id"] == *id);
        let settings = folder.join("browser/Default/Local Extension Settings");
        settings.join(card.unwrap()["browser_id"].as_str().unwrap())
    };
    let kept = [&clock, &notes].map(kept_by);
    for place in &kept {
        std::fs::create_dir_all(place).unwrap();
    }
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
    // Only one of them is gone from the library as well.
    assert_eq!(kept.map(|place| place.exists()), [true, false]);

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
