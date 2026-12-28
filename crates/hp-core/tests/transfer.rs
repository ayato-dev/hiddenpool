//! Profiles go from one computer to another in a file, and nothing of them is lost or told to
//! somebody on the way.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{TestCore, is_asked_for, test_core, ui_env};
use hp_domain::command::{Caller, Command, CommandBus as _, OperationOutcome, Reply};
use hp_domain::profile::EngineId;
use hp_domain::{ProfileId, RouteId};
use hp_engines::Packages;
use serde_json::{Value, json};

const PASSWORD: &str = "seven quiet lamps under water";
const OF_PROFILE: &str = "eleven loud trains above clouds";

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

/// Waits for the end of a long command.
async fn run(core: &TestCore, name: &str, params: Value) -> Result<Value, String> {
    let started = match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Started(started)) => started,
        other => panic!("{name}: {other:?}"),
    };
    match core.wait(started.op_id, Duration::from_secs(60)).await {
        Ok(OperationOutcome::Succeeded(value)) => Ok(value),
        Ok(OperationOutcome::Failed(error)) => {
            let reason = error.message.args.get("reason").cloned();
            Err(reason.unwrap_or_else(|| error.to_string()))
        }
        other => panic!("{name}: {other:?}"),
    }
}

/// A computer with the browser of the tests on it.
async fn computer() -> TestCore {
    let core = test_core().await;
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join(hp_engines::ENGINES);
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    core
}

fn folder(core: &TestCore, id: &Value) -> PathBuf {
    core.dir.path().join("profiles").join(id.as_str().unwrap())
}

fn keep(core: &TestCore, id: &Value, name: &str, content: &[u8]) {
    let path = folder(core, id).join("browser").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn kept(core: &TestCore, id: &Value, name: &str) -> Option<Vec<u8>> {
    std::fs::read(folder(core, id).join("browser").join(name)).ok()
}

async fn profile(core: &TestCore, new: Value) -> Value {
    ask(core, "profile_create", new).await["profiles"][0]["id"].take()
}

/// A profile with everything a profile can have, and the file it is in.
struct Shop {
    core: TestCore,
    id: Value,
    file: String,
}

impl Shop {
    async fn new() -> Self {
        let core = computer().await;
        let text = json!({ "text": "socks5://user:s3cret-word@198.51.100.7:1080" });
        ask(&core, "route_import", text).await;
        let routes = ask(&core, "route_list", json!({})).await;
        let routes = routes["items"].as_array().unwrap();
        let route = routes
            .iter()
            .find(|route| route["kind"] == "proxy")
            .unwrap();
        let group = ask(
            &core,
            "group_create",
            json!({ "name": "UK", "color": "blue" }),
        )
        .await;
        let new = json!({
            "name": "Shop", "engine": "aliasmode", "note": "a note", "tags": ["b", "a"],
            "group_id": group["id"], "route_ids": [route["id"]], "pinned": true,
        });
        let id = profile(&core, new).await;
        keep(
            &core,
            &id,
            "Default/Network/Cookies",
            b"cookies of the shop",
        );
        keep(&core, &id, "Default/Cache/one", b"cache");
        let file = core.dir.path().join("shops.hiddenpool");
        let file = file.to_str().unwrap().to_owned();
        Self { core, id, file }
    }

    async fn export(&self, password: &str) -> Value {
        self.export_without(password, json!([])).await
    }

    async fn export_without(&self, password: &str, without: Value) -> Value {
        let export = json!({
            "profile_ids": [self.id], "path": self.file, "password": password,
            "without": without,
        });
        run(&self.core, "profile_export", export).await.unwrap()
    }

    async fn look(&self, there: &TestCore, password: &str) -> Value {
        let look = json!({ "path": self.file, "password": password });
        ask(there, "profile_import_look", look).await
    }

    async fn import(&self, there: &TestCore, password: &str) -> Result<Value, String> {
        self.import_as(there, password, json!({})).await
    }

    /// `wishes`: what the person has chosen besides the profiles.
    async fn import_as(
        &self,
        there: &TestCore,
        password: &str,
        mut wishes: Value,
    ) -> Result<Value, String> {
        wishes["path"] = json!(self.file);
        wishes["password"] = json!(password);
        wishes["profile_ids"] = json!([self.id]);
        run(there, "profile_import", wishes).await
    }

    /// Gives the profile an extension of the person's own, in a set.
    async fn extend(&self) -> Value {
        let extension = add_extension(&self.core, "Counter").await;
        let set = json!({ "name": "Basics", "extension_ids": [extension["id"]] });
        let set = ask(&self.core, "extension_set_create", set).await;
        let choose = json!({ "profile_ids": [self.id], "add_sets": [set["id"]] });
        ask(&self.core, "profile_extensions", choose).await;
        extension
    }

    fn profile_id(&self) -> ProfileId {
        serde_json::from_value(self.id.clone()).unwrap()
    }

    /// The person has agreed to a place, and a page has looked at the fingerprint.
    async fn look_at_sites(&self) {
        let (id, store) = (self.profile_id(), &self.core.store);
        let (profiles, identities) = (store.profiles(), store.identities());
        let place = json!({ "ip": "198.51.100.7" }).to_string();
        profiles.accept_place(id, place).await.unwrap();
        let (identity, _) = identities.get(id).await.unwrap();
        let saw = json!({ "checked_at": 1, "findings": [{
            "aspect": "calls", "outcome": "wrong", "expected": "198.51.100.7", "actual": "",
        }] });
        let saw = serde_json::from_value(saw).unwrap();
        identities.note_check(id, identity, saw).await.unwrap();
    }

    async fn card(&self, there: &TestCore) -> Value {
        ask(there, "profile_get", json!({ "profile_id": self.id })).await
    }
}

/// Whether the file says it anywhere, for one without a password.
fn tells(file: &str, word: &str) -> bool {
    let file = std::fs::read(file).unwrap();
    file.windows(word.len()).any(|part| part == word.as_bytes())
}

async fn add_extension(core: &TestCore, name: &str) -> Value {
    let files = tempfile::tempdir().unwrap();
    let manifest = json!({ "manifest_version": 3, "name": name, "version": "1.2" });
    std::fs::write(files.path().join("manifest.json"), manifest.to_string()).unwrap();
    ask(core, "extension_add", json!({ "source": files.path() })).await
}

async fn add_proxy(core: &TestCore, address: &str) -> Value {
    let text = json!({ "text": format!("socks5://{address}") });
    ask(core, "route_import", text).await["lines"][0]["route_id"].take()
}

async fn proxies(core: &TestCore) -> Vec<Value> {
    let mut routes = ask(core, "route_list", json!({})).await;
    let mut routes = std::mem::take(routes["items"].as_array_mut().unwrap());
    routes.retain(|route| route["kind"] != "direct");
    routes
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_moves_with_everything_it_has() {
    let (shop, there) = (Shop::new().await, computer().await);
    let made = shop.export(PASSWORD).await;
    assert_eq!(
        (&made["count"], &made["without_data"]),
        (&json!(1), &json!([]))
    );

    let locked = shop.look(&there, "").await;
    assert_eq!(locked["is_locked"], true);
    let look = shop.look(&there, PASSWORD).await;
    assert_eq!(look["profiles"][0]["name"], "Shop");
    assert_eq!(look["profiles"][0]["has_data"], true);
    assert_eq!(look["profiles"][0]["is_here"], false);
    assert_eq!(look["new_routes"], 1);

    shop.import(&there, PASSWORD).await.unwrap();
    let (old, new) = (shop.card(&shop.core).await, shop.card(&there).await);
    for same in [
        "name",
        "note",
        "tags",
        "pinned",
        "engine",
        "route_id",
        "created_at",
    ] {
        assert_eq!(old[same], new[same], "{same}");
    }
    let groups = ask(&there, "group_list", json!({})).await;
    assert_eq!(
        (&groups[0]["name"], &groups[0]["color"]),
        (&json!("UK"), &json!("blue"))
    );
    assert_eq!(new["group_id"], groups[0]["id"]);
    let cookies = kept(&there, &shop.id, "Default/Network/Cookies");
    assert_eq!(cookies.unwrap(), b"cookies of the shop");
    assert_eq!(kept(&there, &shop.id, "Default/Cache/one"), None);
    // The proxy has come with its password.
    let [proxy] = &proxies(&there).await[..] else {
        panic!("not one proxy")
    };
    assert_eq!(
        (&proxy["password"], &proxy["profiles"]),
        (&json!("set"), &json!(1))
    );
    let link = json!({ "route_id": proxy["id"], "with_password": true });
    let link = ask(&there, "route_link", link).await.to_string();
    assert!(link.contains("s3cret-word"), "{link}");
    let seed = json!({ "profile_id": shop.id });
    let seed = async |core| ask(core, "fingerprint_get", seed.clone()).await["identity"].take();
    assert_eq!(seed(&shop.core).await, seed(&there).await);

    // A second time there is nothing to bring, not even when it lies in the bin.
    let ids = json!({ "profile_ids": [shop.id] });
    for (work, is_in_trash) in [("profile_restore", false), ("profile_trash", true)] {
        ask(&there, work, ids.clone()).await;
        let profile = shop.look(&there, PASSWORD).await["profiles"][0].take();
        assert_eq!(profile["is_here"], true);
        assert_eq!(profile["is_in_trash"], is_in_trash);
        assert_eq!(
            shop.import(&there, PASSWORD).await.unwrap_err(),
            "transfer_nothing"
        );
    }
    assert_eq!(proxies(&there).await.len(), 1);
    // Nothing of the work stays on the disk.
    let left = std::fs::read_dir(there.dir.path().join("profiles/.purge"));
    assert_eq!(left.unwrap().count(), 0);
}

/// As an antivirus does it: Windows gives a folder no other name while a file in it is open.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn files_somebody_looks_at_do_not_keep_a_profile_out() {
    let (shop, there) = (Shop::new().await, computer().await);
    shop.export(PASSWORD).await;
    let purge = there.dir.path().join("profiles/.purge");
    let inside = format!("data/{}/browser/Default/Network/Cookies", shop.id);
    let inside = inside.replace('"', "");
    let looks = std::thread::spawn(move || {
        loop {
            let brought = std::fs::read_dir(&purge).into_iter().flatten().flatten();
            let mut files = brought.map(|folder| folder.path().join(&inside));
            if let Some(held) = files.find_map(|file| std::fs::File::open(file).ok()) {
                std::thread::sleep(Duration::from_secs(2));
                return drop(held);
            }
        }
    });
    shop.import(&there, PASSWORD).await.unwrap();
    looks.join().unwrap();
    let cookies = kept(&there, &shop.id, "Default/Network/Cookies");
    assert_eq!(cookies.unwrap(), b"cookies of the shop");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_file_tells_nothing_without_its_password() {
    let (shop, there) = (Shop::new().await, computer().await);
    shop.export(PASSWORD).await;
    let file = std::fs::read(&shop.file).unwrap();
    for secret in ["Shop", "s3cret-word", "cookies of the shop", "a note"] {
        let is_there = file
            .windows(secret.len())
            .any(|part| part == secret.as_bytes());
        assert!(!is_there, "{secret}");
    }
    let wrong = json!({ "path": shop.file, "password": "eight quiet lamps under water" });
    let wrong = there.dispatch(ui_env("profile_import_look", wrong)).await;
    let wrong = wrong.unwrap_err();
    assert_eq!(wrong.message.args["reason"], "transfer_wrong_password");
    // An easy password protects nothing.
    let weak = json!({ "profile_ids": [shop.id], "path": shop.file, "password": "short" });
    let weak = run(&shop.core, "profile_export", weak).await;
    assert_eq!(weak.unwrap_err(), "password_short");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_password_only_the_settings_go() {
    let (shop, there) = (Shop::new().await, computer().await);
    shop.export("").await;
    let file = std::fs::read(&shop.file).unwrap();
    for secret in ["s3cret-word", "cookies of the shop"] {
        let is_there = file
            .windows(secret.len())
            .any(|part| part == secret.as_bytes());
        assert!(!is_there, "{secret}");
    }
    let look = shop.look(&there, "").await;
    assert_eq!(
        (&look["is_locked"], &look["profiles"][0]["has_data"]),
        (&json!(false), &json!(false))
    );
    shop.import(&there, "").await.unwrap();
    assert_eq!(shop.card(&there).await["note"], "a note");
    assert!(!folder(&there, &shop.id).exists());
    // The proxy is there and wants its password.
    assert_eq!(proxies(&there).await[0]["password"], "lost");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_goes_without_its_proxy_and_keeps_its_sign_ins() {
    let (shop, there) = (Shop::new().await, computer().await);
    shop.export_without(PASSWORD, json!(["proxies"])).await;
    let look = shop.look(&there, PASSWORD).await;
    assert_eq!(look["parts"], json!(["browser_data", "labels"]));
    assert_eq!(look["new_routes"], 0);
    shop.import(&there, PASSWORD).await.unwrap();
    assert_eq!(proxies(&there).await.len(), 0);
    let cookies = kept(&there, &shop.id, "Default/Network/Cookies");
    assert_eq!(cookies.unwrap(), b"cookies of the shop");
    let card = shop.card(&there).await;
    assert_eq!(card["note"], "a note");
    // Nobody lets it show this computer by itself.
    let launch = json!({ "profile_ids": [shop.id], "wait_s": 30 });
    let sessions = ask(&there, "profile_launch", launch).await;
    assert_eq!(sessions[0]["state"], "failed");
    assert_eq!(sessions[0]["problem"], "direct_asks");
    // At home it has everything as before.
    assert_ne!(shop.card(&shop.core).await["route_id"], card["route_id"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn whatever_stays_behind_is_not_in_the_file() {
    let (shop, there) = (Shop::new().await, computer().await);
    shop.extend().await;
    // Both name the proxy as well.
    shop.look_at_sites().await;
    let words = ["198.51.100.7", "Counter", "Basics", "a note", "UK"];
    shop.export("").await;
    for word in words {
        assert!(tells(&shop.file, word), "{word}");
    }
    let parts = json!(["proxies", "extensions", "labels"]);
    assert_eq!(shop.look(&there, "").await["parts"], parts);
    shop.export_without("", parts).await;
    for word in words {
        assert!(!tells(&shop.file, word), "{word}");
    }
    let look = shop.look(&there, "").await;
    assert_eq!(
        (&look["parts"], &look["new_extensions"]),
        (&json!([]), &json!([]))
    );
    shop.import(&there, "").await.unwrap();
    let card = shop.card(&there).await;
    assert_eq!(
        (&card["name"], &card["pinned"]),
        (&json!("Shop"), &json!(false))
    );
    assert_eq!(
        (&card["tags"], &card["group_id"]),
        (&json!([]), &Value::Null)
    );
    assert_eq!(ask(&there, "group_list", json!({})).await, json!([]));
}

/// The other computer has another graphics card, and its owner may be somebody else.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_is_looked_at_anew_where_it_comes_in() {
    for is_sealed in [false, true] {
        let (shop, there) = (Shop::new().await, computer().await);
        shop.look_at_sites().await;
        let password = json!({ "profile_ids": [shop.id], "password": OF_PROFILE });
        if is_sealed {
            ask(&shop.core, "profile_seal", password.clone()).await;
            until_closed(&shop.core).await;
        }
        shop.export(PASSWORD).await;
        shop.import(&there, PASSWORD).await.unwrap();
        if is_sealed {
            ask(&there, "profile_unlock", password).await;
        }
        let id = shop.profile_id();
        for (core, is_there) in [(&shop.core, true), (&there, false)] {
            let place = core.store.profiles().accepted_place(id).await.unwrap();
            let check = core.store.identities().last_check(id).await.unwrap();
            let found = (place.is_some(), check.is_some());
            assert_eq!(found, (is_there, is_there), "{is_sealed}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_ins_can_stay_at_home_while_the_password_of_the_proxy_goes() {
    let (shop, there) = (Shop::new().await, computer().await);
    // It is open, and nobody needs its data.
    let launch = json!({ "profile_ids": [shop.id], "allow_direct": true });
    ask(&shop.core, "profile_launch", launch).await;
    let made = shop.export_without(PASSWORD, json!(["browser_data"])).await;
    assert_eq!(made["without_data"], json!([]));
    let look = shop.look(&there, PASSWORD).await;
    assert_eq!(look["parts"], json!(["proxies", "labels"]));
    shop.import(&there, PASSWORD).await.unwrap();
    assert_eq!(proxies(&there).await[0]["password"], "set");
    assert!(!folder(&there, &shop.id).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_gets_the_file_takes_what_they_want() {
    let shop = Shop::new().await;
    shop.extend().await;
    shop.export(PASSWORD).await;

    let there = computer().await;
    let without = json!(["browser_data", "proxies", "extensions", "labels"]);
    let nothing = json!({ "without": without });
    shop.import_as(&there, PASSWORD, nothing).await.unwrap();
    assert!(!folder(&there, &shop.id).exists());
    assert_eq!(proxies(&there).await.len(), 0);
    let library = ask(&there, "extension_list", json!({})).await;
    assert_eq!(
        (&library["extensions"], &library["sets"]),
        (&json!([]), &json!([]))
    );
    assert_eq!(shop.card(&there).await["note"], "");

    // With a proxy and a group of their own.
    let there = computer().await;
    let own = add_proxy(&there, "203.0.113.9:1080").await;
    let group = json!({ "name": "Mine", "color": "red" });
    let group = ask(&there, "group_create", group).await;
    let wishes = json!({ "route_ids": [own], "group_id": group["id"] });
    shop.import_as(&there, PASSWORD, wishes).await.unwrap();
    let card = shop.card(&there).await;
    assert_eq!((&card["route_id"], &card["group_id"]), (&own, &group["id"]));
    assert_eq!(card["note"], "a note");
    assert_eq!(proxies(&there).await.len(), 1);
    assert!(kept(&there, &shop.id, "Default/Network/Cookies").is_some());

    // Somebody has deleted that proxy meanwhile: nothing comes, and nothing stays.
    let there = computer().await;
    let gone = add_proxy(&there, "203.0.113.9:1080").await;
    ask(&there, "route_delete", json!({ "route_ids": [gone] })).await;
    let wishes = json!({ "route_ids": [gone] });
    shop.import_as(&there, PASSWORD, wishes).await.unwrap_err();
    assert!(!folder(&there, &shop.id).exists());
    let left = ask(&there, "profile_list", json!({})).await;
    assert_eq!(left["items"], json!([]));
}

/// A wallet is not for whoever gets the sign-ins, and neither is what the browser has downloaded.
#[tokio::test(flavor = "multi_thread")]
async fn downloads_and_the_data_of_extensions_go_only_with_a_word_of_the_person() {
    let shop = Shop::new().await;
    let names = [
        "Default/Network/Cookies",
        "Default/Local Extension Settings/a/CURRENT",
        "../downloads/report.pdf",
    ];
    for name in &names[1..] {
        keep(&shop.core, &shop.id, name, b"of the person");
    }
    let bring = async |without: Value| {
        let there = computer().await;
        let wishes = json!({ "without": without });
        shop.import_as(&there, PASSWORD, wishes).await.unwrap();
        names.map(|name| kept(&there, &shop.id, name).is_some())
    };
    let parts = async || shop.look(&shop.core, PASSWORD).await["parts"].take();
    let without = json!(["downloads", "extensions"]);
    shop.export(PASSWORD).await;
    let all = json!(["browser_data", "downloads", "proxies", "labels"]);
    assert_eq!(parts().await, all);
    assert_eq!(bring(json!([])).await, [true; 3]);
    assert_eq!(bring(without.clone()).await, [true, false, false]);
    shop.export_without(PASSWORD, without).await;
    let left = json!(["browser_data", "proxies", "labels"]);
    assert_eq!(parts().await, left);
    assert_eq!(bring(json!([])).await, [true, false, false]);
}

/// Chrome does not believe settings that were made on another computer.
#[tokio::test(flavor = "multi_thread")]
async fn extensions_put_into_chrome_by_hand_are_named() {
    let shop = Shop::new().await;
    let [of_store, of_folder, of_ours] = ["a", "b", "c"].map(|letter| letter.repeat(32));
    let settings = json!({ "extensions": { "settings": {
        of_store: { "location": 1, "manifest": { "name": "Notes" } },
        of_folder: { "location": 4, "manifest": { "name": "Work" } },
        of_ours: { "location": 8, "manifest": { "name": "Clock" } },
    } } });
    let settings = settings.to_string();
    keep(
        &shop.core,
        &shop.id,
        "Default/Secure Preferences",
        settings.as_bytes(),
    );
    let made = shop.export(PASSWORD).await;
    assert_eq!(made["lost_extensions"], json!(["Notes", "Work"]));
    let made = shop.export_without(PASSWORD, json!(["extensions"])).await;
    assert_eq!(made["lost_extensions"], json!([]));
}

/// Without a word the profile would open there and lack its blocker of advertisements.
#[tokio::test(flavor = "multi_thread")]
async fn extensions_whose_files_are_gone_are_named_on_both_computers() {
    let (shop, there) = (Shop::new().await, computer().await);
    shop.extend().await;
    std::fs::remove_dir_all(shop.core.dir.path().join("extensions")).unwrap();
    let made = shop.export("").await;
    assert_eq!(made["lost_extensions"], json!(["Counter"]));
    let come = shop.import(&there, "").await.unwrap();
    assert_eq!(come["lost_extensions"], json!(["Counter"]));
    assert_eq!(come["profile_ids"], json!([shop.id]));
}

/// Something has held the folder when the profile came, and nobody has opened it since.
#[tokio::test(flavor = "multi_thread")]
async fn data_that_still_lie_beside_their_place_go_along() {
    let (shop, there) = (Shop::new().await, computer().await);
    let place = folder(&shop.core, &shop.id);
    let aside = place.with_file_name(".purge");
    std::fs::create_dir_all(&aside).unwrap();
    std::fs::rename(&place, aside.join(shop.id.as_str().unwrap())).unwrap();
    shop.export(PASSWORD).await;
    shop.import(&there, PASSWORD).await.unwrap();
    let cookies = kept(&there, &shop.id, "Default/Network/Cookies");
    assert_eq!(cookies.unwrap(), b"cookies of the shop");
}

#[tokio::test(flavor = "multi_thread")]
async fn own_proxies_are_given_out_in_turn() {
    let (shop, there) = (Shop::new().await, computer().await);
    let new = json!({ "name": "Row", "count": 3, "engine": "aliasmode" });
    let new = ask(&shop.core, "profile_create", new).await;
    let ids: Vec<Value> = (0..3).map(|ix| new["profiles"][ix]["id"].clone()).collect();
    let export = json!({ "profile_ids": ids, "path": shop.file });
    run(&shop.core, "profile_export", export).await.unwrap();
    let first = add_proxy(&there, "203.0.113.9:1080").await;
    let second = add_proxy(&there, "203.0.113.10:1080").await;
    let import = json!({ "path": shop.file, "profile_ids": ids, "route_ids": [first, second] });
    run(&there, "profile_import", import).await.unwrap();
    let cards = ask(&there, "profile_list", json!({})).await;
    let count = |route: &Value| {
        let cards = cards["items"].as_array().unwrap().iter();
        cards.filter(|card| card["route_id"] == *route).count()
    };
    assert_eq!((count(&first), count(&second)), (2, 1));
}

/// Nobody can take anything out of what a password hides, but what lies beside it stays behind.
#[tokio::test(flavor = "multi_thread")]
async fn a_sealed_profile_goes_without_its_proxy_too() {
    let (shop, there) = (Shop::new().await, computer().await);
    let ids = json!([shop.id]);
    let password = json!({ "profile_ids": ids, "password": OF_PROFILE });
    ask(&shop.core, "profile_seal", password.clone()).await;
    until_closed(&shop.core).await;
    shop.export_without(PASSWORD, json!(["proxies", "labels"]))
        .await;
    assert_eq!(shop.look(&there, PASSWORD).await["new_routes"], 0);
    let group = json!({ "name": "Mine", "color": "red" });
    let group = ask(&there, "group_create", group).await;
    let own = add_proxy(&there, "203.0.113.9:1080").await;
    let wishes = json!({ "route_ids": [own], "group_id": group["id"] });
    shop.import_as(&there, PASSWORD, wishes).await.unwrap();
    assert_eq!(shop.card(&there).await["group_id"], group["id"]);
    ask(&there, "profile_unlock", password).await;
    // It would rather not open than show this computer.
    let launch = json!({ "profile_ids": ids, "allow_direct": true, "wait_s": 30 });
    let sessions = ask(&there, "profile_launch", launch).await;
    assert_eq!(sessions[0]["problem"], "no_route");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_program_a_new_proxy_needs_is_brought() {
    let (shop, there) = (Shop::new().await, computer().await);
    let tor = ask(&shop.core, "route_create", json!({ "kind": "tor" })).await;
    let change = json!({ "profile_id": shop.id, "patch": { "route_id": tor["id"] } });
    ask(&shop.core, "profile_update", change).await;
    shop.export("").await;
    shop.import(&there, "").await.unwrap();
    is_asked_for(&there, "tor").await;
}

/// The other computer has the same group and the same proxy already, under other ids.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_there_already_is_used() {
    let (shop, there) = (Shop::new().await, computer().await);
    shop.export(PASSWORD).await;
    let group = ask(&there, "group_create", json!({ "name": "uk" })).await;
    let text = json!({ "text": "socks5://user:s3cret-word@198.51.100.7:1080" });
    ask(&there, "route_import", text).await;
    let own = proxies(&there).await[0]["id"].clone();
    assert_eq!(shop.look(&there, PASSWORD).await["new_routes"], 0);
    shop.import(&there, PASSWORD).await.unwrap();
    let card = shop.card(&there).await;
    assert_eq!((&card["group_id"], &card["route_id"]), (&group["id"], &own));
    assert_eq!(proxies(&there).await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sealed_profile_stays_sealed_on_its_way() {
    let (shop, there) = (Shop::new().await, computer().await);
    let ids = json!([shop.id]);
    let seal = json!({ "profile_ids": ids, "password": OF_PROFILE });
    ask(&shop.core, "profile_seal", seal).await;
    until_closed(&shop.core).await;
    shop.export(PASSWORD).await;
    let look = shop.look(&there, PASSWORD).await;
    assert_eq!(look["profiles"][0]["engine"], Value::Null);
    shop.import(&there, PASSWORD).await.unwrap();
    let card = shop.card(&there).await;
    assert_eq!((&card["name"], &card["note"]), (&json!("Shop"), &json!("")));
    assert_eq!(card["seal"]["is_locked"], true);

    let unlock = json!({ "profile_ids": ids, "password": OF_PROFILE });
    let open = ask(&there, "profile_unlock", unlock).await;
    assert_eq!(open["profiles"][0]["note"], "a note");
    // It finds its proxy, though nobody could tell before that it needs it.
    assert_eq!(
        open["profiles"][0]["route_id"],
        proxies(&there).await[0]["id"]
    );
    let unseal = json!({ "profile_ids": ids, "password": OF_PROFILE });
    ask(&there, "profile_unseal", unseal).await;
    until_closed(&there).await;
    let cookies = kept(&there, &shop.id, "Default/Network/Cookies");
    assert_eq!(cookies.unwrap(), b"cookies of the shop");
}

/// The number in the database is that of the day the copy was made.
#[tokio::test(flavor = "multi_thread")]
async fn a_database_older_than_the_files_does_not_cost_the_data_on_their_way() {
    let (shop, there) = (Shop::new().await, computer().await);
    let password = json!({ "profile_ids": [shop.id], "password": OF_PROFILE });
    ask(&shop.core, "profile_seal", password.clone()).await;
    until_closed(&shop.core).await;
    let older = "UPDATE profile_seal SET generation = 0";
    shop.core.store.write_raw_for_test(older).await.unwrap();
    assert_eq!(shop.export(PASSWORD).await["without_data"], json!([]));
    shop.import(&there, PASSWORD).await.unwrap();
    ask(&there, "profile_unseal", password).await;
    until_closed(&there).await;
    let cookies = kept(&there, &shop.id, "Default/Network/Cookies");
    assert_eq!(cookies.unwrap(), b"cookies of the shop");

    // What a crash has left in the open nobody can take along, and that is told.
    std::fs::create_dir_all(folder(&shop.core, &shop.id)).unwrap();
    assert_eq!(
        shop.export(PASSWORD).await["without_data"],
        json!([shop.id])
    );
}

/// With the largest number there is no next one, and the profile could never be sealed again.
#[tokio::test(flavor = "multi_thread")]
async fn an_archive_with_a_number_nobody_reaches_is_refused() {
    let (shop, there) = (Shop::new().await, computer().await);
    let direct = json!({ "profile_id": shop.id, "patch": { "route_id": RouteId::DIRECT } });
    ask(&shop.core, "profile_update", direct).await;
    let ids = json!([shop.id]);
    let password = json!({ "profile_ids": ids, "password": OF_PROFILE });
    ask(&shop.core, "profile_seal", password).await;
    until_closed(&shop.core).await;
    let made_up = "UPDATE profile_seal SET generation = 5000000000";
    shop.core.store.write_raw_for_test(made_up).await.unwrap();
    let launch = json!({ "profile_ids": ids, "allow_direct": true, "wait_s": 30 });
    let open = ask(&shop.core, "profile_launch", launch).await;
    assert_eq!(open[0]["state"], "running");
    ask(&shop.core, "profile_stop", json!({ "profile_ids": ids })).await;
    until_closed(&shop.core).await;
    assert_eq!(shop.export(PASSWORD).await["without_data"], json!([]));
    let refused = shop.import(&there, PASSWORD).await.unwrap_err();
    assert_eq!(refused, "transfer_damaged");
}

/// Where data lie that nobody knew of when the profile came in, and their archive if it has a
/// password.
fn put_aside(core: &TestCore, id: &Value) -> [PathBuf; 2] {
    let folder = folder(core, id).with_extension("old");
    let there = std::fs::read_dir(folder).unwrap().next().unwrap().unwrap();
    let id = id.as_str().unwrap();
    [id.to_owned(), format!("{id}.sealed/1.hpa")].map(|place| there.path().join(place))
}

/// The database was an older copy, and the person brings the profile back from a file.
#[tokio::test(flavor = "multi_thread")]
async fn data_of_a_forgotten_profile_are_not_lost_to_older_ones() {
    let (shop, there) = (Shop::new().await, computer().await);
    shop.export(PASSWORD).await;
    keep(&there, &shop.id, "Cookies", b"of yesterday");
    let gone = add_proxy(&there, "203.0.113.9:1080").await;
    ask(&there, "route_delete", json!({ "route_ids": [gone] })).await;
    let refused = json!({ "route_ids": [gone] });
    let refused = shop.import_as(&there, PASSWORD, refused).await;
    refused.unwrap_err();
    assert_eq!(kept(&there, &shop.id, "Cookies").unwrap(), b"of yesterday");

    shop.import(&there, PASSWORD).await.unwrap();
    let cookies = kept(&there, &shop.id, "Default/Network/Cookies");
    assert_eq!(cookies.unwrap(), b"cookies of the shop");
    assert_eq!(kept(&there, &shop.id, "Cookies"), None);
    let [spared, archive] = put_aside(&there, &shop.id);
    let cookies = std::fs::read(spared.join("browser/Cookies"));
    assert_eq!(cookies.unwrap(), b"of yesterday");

    // A password is for them too.
    let password = json!({ "profile_ids": [shop.id], "password": OF_PROFILE });
    ask(&there, "profile_seal", password).await;
    until_closed(&there).await;
    assert!(!spared.exists() && archive.exists());
}

/// Nobody can encrypt them before the password is given, and that is no secret.
#[tokio::test(flavor = "multi_thread")]
async fn forgotten_data_of_a_sealed_profile_wait_for_its_password() {
    let (shop, there) = (Shop::new().await, computer().await);
    let password = json!({ "profile_ids": [shop.id], "password": OF_PROFILE });
    ask(&shop.core, "profile_seal", password.clone()).await;
    until_closed(&shop.core).await;
    shop.export(PASSWORD).await;
    keep(&there, &shop.id, "Cookies", b"of yesterday");
    shop.import(&there, PASSWORD).await.unwrap();
    let sessions = ask(&there, "session_list", json!({})).await;
    assert_eq!(
        (&sessions[0]["profile_id"], &sessions[0]["state"]),
        (&shop.id, &json!("failed"))
    );
    ask(&there, "profile_unlock", password).await;
    until_closed(&there).await;
    let [spared, archive] = put_aside(&there, &shop.id);
    assert!(!spared.exists() && archive.exists());
}

/// Open data are taken for newer than an archive, and these are of another time.
#[tokio::test(flavor = "multi_thread")]
async fn a_sealed_profile_does_not_open_with_forgotten_data() {
    let (shop, there) = (Shop::new().await, computer().await);
    let password = json!({ "profile_ids": [shop.id], "password": OF_PROFILE });
    ask(&shop.core, "profile_seal", password.clone()).await;
    until_closed(&shop.core).await;
    shop.export(PASSWORD).await;
    keep(&there, &shop.id, "Cookies", b"of yesterday");
    shop.import(&there, PASSWORD).await.unwrap();
    assert!(!folder(&there, &shop.id).exists());
    ask(&there, "profile_unseal", password).await;
    until_closed(&there).await;
    assert_eq!(kept(&there, &shop.id, "Cookies"), None);
    let cookies = kept(&there, &shop.id, "Default/Network/Cookies");
    assert_eq!(cookies.unwrap(), b"cookies of the shop");
}

/// Nobody could tell before what it names, and the other computer calls that something else.
#[tokio::test(flavor = "multi_thread")]
async fn a_sealed_profile_finds_its_things_as_soon_as_it_is_unlocked() {
    let (shop, there) = (Shop::new().await, computer().await);
    let extension = shop.extend().await;
    let ids = json!([shop.id]);
    let without = json!({ "profile_ids": ids, "remove": [extension["id"]] });
    ask(&shop.core, "profile_extensions", without).await;
    let trusts = json!({ "profile_id": shop.id, "patch": {
        "skip_direct_prompt": true, "ignores_new_address": true } });
    ask(&shop.core, "profile_update", trusts.clone()).await;
    let password = json!({ "profile_ids": ids, "password": OF_PROFILE });
    ask(&shop.core, "profile_seal", password.clone()).await;
    until_closed(&shop.core).await;
    shop.export(PASSWORD).await;
    let text = json!({ "text": "socks5://user:s3cret-word@198.51.100.7:1080" });
    ask(&there, "route_import", text).await;
    shop.import(&there, PASSWORD).await.unwrap();
    ask(&there, "profile_unlock", password.clone()).await;
    let card = shop.card(&there).await;
    assert_eq!(card["route_id"], proxies(&there).await[0]["id"]);
    let library = ask(&there, "extension_list", json!({})).await;
    let (one, set) = (&library["extensions"][0], &library["sets"][0]);
    assert_eq!(card["extensions"]["sets"], json!([set["id"]]));
    assert_eq!(card["extensions"]["removed"], json!([one["id"]]));
    // Whether sites may see this computer is asked anew, and only once. Neither does a file from
    // elsewhere silence anything here.
    let trusted = |card: &Value| {
        let keys = ["skip_direct_prompt", "ignores_new_address"];
        keys.map(|key| card[key].clone())
    };
    assert_eq!(trusted(&card), [json!(false), json!(false)]);
    ask(&there, "profile_update", trusts).await;
    ask(&there, "profile_lock", json!({ "profile_ids": ids })).await;
    ask(&there, "profile_unlock", password).await;
    let card = shop.card(&there).await;
    assert_eq!(trusted(&card), [json!(true), json!(true)]);
}

async fn until_closed(core: &TestCore) {
    for _ in 0..1000 {
        if ask(core, "session_list", json!({})).await == json!([]) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("still busy");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_profile_goes_without_its_data() {
    let (shop, there) = (Shop::new().await, computer().await);
    let direct = json!({ "name": "Open", "engine": "aliasmode" });
    let open = profile(&shop.core, direct).await;
    let launch = json!({ "profile_ids": [open], "allow_direct": true, "wait_s": 30 });
    let sessions = ask(&shop.core, "profile_launch", launch).await;
    assert_eq!(sessions[0]["state"], "running");
    let export = json!({
        "profile_ids": [shop.id, open], "path": shop.file, "password": PASSWORD,
    });
    let made = run(&shop.core, "profile_export", export).await.unwrap();
    assert_eq!(
        (&made["count"], &made["without_data"]),
        (&json!(2), &json!([open]))
    );
    let look = shop.look(&there, PASSWORD).await;
    let has_data = |ix: usize| look["profiles"][ix]["has_data"].clone();
    assert_eq!((has_data(0), has_data(1)), (json!(false), json!(true)));
    // The one that was closed is closed again and can be opened.
    let sessions = ask(&shop.core, "session_list", json!({})).await;
    assert_eq!(sessions.as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_file_leaves_nothing_behind() {
    let (shop, there) = (Shop::new().await, computer().await);
    shop.export(PASSWORD).await;
    let whole = std::fs::read(&shop.file).unwrap();
    let mut changed = whole.clone();
    let last = changed.len() - 1;
    changed[last] ^= 1;
    for damaged in [&changed[..], &whole[..whole.len() - 20]] {
        std::fs::write(&shop.file, damaged).unwrap();
        let refused = shop.import(&there, PASSWORD).await;
        assert_eq!(refused.unwrap_err(), "transfer_damaged");
    }
    assert!(!folder(&there, &shop.id).exists());
    assert_eq!(proxies(&there).await.len(), 0);
    assert_eq!(
        ask(&there, "profile_list", json!({})).await["items"],
        json!([])
    );

    for other in ["", "hello", "PK\u{3}\u{4}"] {
        std::fs::write(&shop.file, other).unwrap();
        let look = json!({ "path": shop.file });
        let refused = there.dispatch(ui_env("profile_import_look", look)).await;
        let refused = refused.unwrap_err();
        assert_eq!(
            refused.message.args["reason"], "transfer_not_one",
            "{other}"
        );
    }
    let nowhere = json!({ "path": there.dir.path().join("nowhere") });
    let refused = there.dispatch(ui_env("profile_import_look", nowhere)).await;
    assert_eq!(
        refused.unwrap_err().message.args["reason"],
        "transfer_unreadable"
    );
}

/// Extensions of the person and proxies one after another: what stands behind a profile.
#[tokio::test(flavor = "multi_thread")]
async fn extensions_and_chains_come_along() {
    let (shop, there) = (Shop::new().await, computer().await);
    let extension = shop.extend().await;
    let text = json!({ "text": "socks5://198.51.100.8:1080" });
    ask(&shop.core, "route_import", text).await;
    let hops: Vec<Value> = proxies(&shop.core)
        .await
        .iter()
        .map(|route| route["id"].clone())
        .collect();
    let chain = json!({ "name": "Both", "kind": "chain", "hops": hops });
    let chain = ask(&shop.core, "route_create", chain).await;
    let give = json!({ "profile_id": shop.id, "patch": { "route_id": chain["id"] } });
    ask(&shop.core, "profile_update", give).await;

    shop.export(PASSWORD).await;
    let look = shop.look(&there, PASSWORD).await;
    assert_eq!(
        (&look["new_routes"], &look["new_extensions"]),
        (&json!(3), &json!(["Counter"]))
    );
    shop.import(&there, PASSWORD).await.unwrap();
    let card = shop.card(&there).await;
    assert_eq!(card["route_id"], chain["id"]);
    let come = proxies(&there).await;
    let own = come.iter().find(|route| route["kind"] == "chain").unwrap();
    assert_eq!((&own["hops"], come.len()), (&chain["hops"], 3));
    let library = ask(&there, "extension_list", json!({})).await;
    let (one, set) = (&library["extensions"][0], &library["sets"][0]);
    assert_eq!(
        (&one["name"]["first"], &set["name"]),
        (&json!("Counter"), &json!("Basics"))
    );
    // The browser calls it as before: what it has kept belongs to that name.
    assert_eq!(one["browser_id"], extension["browser_id"]);
    assert_eq!(
        (&set["extensions"][0], &card["extensions"]["sets"][0]),
        (&one["id"], &set["id"])
    );
    let folders = std::fs::read_dir(there.dir.path().join("extensions")).unwrap();
    assert_eq!(folders.count(), 1);
}

/// Whoever has made the file may have written anything into it.
#[tokio::test(flavor = "multi_thread")]
async fn an_extension_of_a_file_does_not_take_the_place_of_another() {
    let (shop, there) = (Shop::new().await, computer().await);
    shop.extend().await;
    let own = add_extension(&there, "Blocker").await;
    let id = own["id"].as_str().unwrap();
    let forge = format!(
        "UPDATE extension SET id = '{id}', card = json_set(card, '$.id', '{id}', \
         '$.origin', 'chrome_store'); UPDATE extension_set SET extensions = '[\"{id}\"]'"
    );
    shop.core
        .store
        .write_raw_for_test(forge.leak())
        .await
        .unwrap();
    shop.export(PASSWORD).await;
    shop.import(&there, PASSWORD).await.unwrap();
    let library = ask(&there, "extension_list", json!({})).await;
    let [first, second] = &library["extensions"].as_array().unwrap()[..] else {
        panic!("{library}")
    };
    assert_eq!(first, &own);
    assert_eq!(second["name"]["first"], "Counter");
    assert_eq!(second["origin"], "file", "no store has said so");
    assert_eq!(library["sets"][0]["extensions"], json!([second["id"]]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_can_stop_it_and_nothing_is_left() {
    let (shop, there) = (Shop::new().await, computer().await);
    keep(&shop.core, &shop.id, "Default/large", &vec![7; 48 << 20]);
    let export = json!({ "profile_ids": [shop.id], "path": shop.file, "password": PASSWORD });
    std::fs::write(&shop.file, "an older file").unwrap();
    let Ok(Reply::Started(started)) = shop.core.dispatch(ui_env("profile_export", export)).await
    else {
        panic!("it does not start")
    };
    ask(
        &shop.core,
        "operation_cancel",
        json!({ "op_id": started.op_id }),
    )
    .await;
    let ended = shop.core.wait(started.op_id, Duration::from_secs(60)).await;
    assert_eq!(ended.unwrap(), OperationOutcome::Cancelled);
    assert_eq!(std::fs::read(&shop.file).unwrap(), b"an older file");
    assert!(!Path::new(&format!("{}.partial", shop.file)).exists());
    assert_eq!(ask(&shop.core, "session_list", json!({})).await, json!([]));

    shop.export(PASSWORD).await;
    let import = json!({ "path": shop.file, "password": PASSWORD, "profile_ids": [shop.id] });
    let Ok(Reply::Started(started)) = there.dispatch(ui_env("profile_import", import)).await else {
        panic!("it does not start")
    };
    ask(
        &there,
        "operation_cancel",
        json!({ "op_id": started.op_id }),
    )
    .await;
    let ended = there.wait(started.op_id, Duration::from_secs(60)).await;
    assert_eq!(ended.unwrap(), OperationOutcome::Cancelled);
    assert!(!folder(&there, &shop.id).exists());
}

/// The key of the cookies belongs to one person on one computer. In the file it goes along, and
/// at its end it belongs to whoever is there.
#[tokio::test(flavor = "multi_thread")]
async fn the_cookies_open_on_the_other_computer() {
    let (shop, there) = (Shop::new().await, computer().await);
    keep(&shop.core, &shop.id, "Local State", br#"{"other":1}"#);
    let own = folder(&shop.core, &shop.id);
    // A Mac has one key for all.
    hp_engines::bind_cookie_key(&own, &[7; 32]).unwrap();
    let own = hp_engines::cookie_key(&own).unwrap();
    assert!(cfg!(not(windows)) || **own == [7; 32]);
    shop.export(PASSWORD).await;
    shop.import(&there, PASSWORD).await.unwrap();
    let key = hp_engines::cookie_key(&folder(&there, &shop.id)).unwrap();
    assert_eq!(key, own);
    // Whatever else is chosen there could be somebody else's choice.
    let state = kept(&there, &shop.id, "Local State").unwrap();
    let state: Value = serde_json::from_slice(&state).unwrap();
    assert_eq!(state["other"], Value::Null);
}

/// A browser loads libraries and extensions its data name, and starts programs.
#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_brings_data_and_nothing_a_browser_starts() {
    let shop = Shop::new().await;
    let programs = [
        "pkcs11.txt",
        "WidevineCdm/4.10/_platform_specific/win_x64/widevinecdm.dll",
        "NativeMessagingHosts/a.json",
    ];
    for name in programs {
        keep(&shop.core, &shop.id, name, b"library=a.dll");
    }
    let has_only_data = |core: &TestCore| {
        let cookies = kept(core, &shop.id, "Default/Network/Cookies");
        assert_eq!(cookies.unwrap(), b"cookies of the shop");
        for name in programs {
            assert_eq!(kept(core, &shop.id, name), None, "{name}");
        }
    };
    shop.export(PASSWORD).await;
    let there = computer().await;
    shop.import(&there, PASSWORD).await.unwrap();
    has_only_data(&there);

    // Nobody can look into an archive before its password is given.
    let password = json!({ "profile_ids": [shop.id], "password": OF_PROFILE });
    ask(&shop.core, "profile_seal", password.clone()).await;
    until_closed(&shop.core).await;
    shop.export(PASSWORD).await;
    let there = computer().await;
    shop.import(&there, PASSWORD).await.unwrap();
    ask(&there, "profile_unlock", password.clone()).await;
    ask(&there, "profile_unseal", password.clone()).await;
    until_closed(&there).await;
    has_only_data(&there);

    // At home everything is as it was.
    ask(&shop.core, "profile_unlock", password.clone()).await;
    ask(&shop.core, "profile_unseal", password).await;
    until_closed(&shop.core).await;
    assert!(kept(&shop.core, &shop.id, programs[0]).is_some());
}

/// A file without a password, which a stranger has changed: `from` is `to` in it now. A TAR knows
/// how long its parts are, so a note gives way.
async fn changed_by_a_stranger(shop: &Shop, from: &str, to: &str) {
    let note = json!({ "note": "x".repeat(200) });
    let update = json!({ "profile_id": shop.id, "patch": note });
    ask(&shop.core, "profile_update", update).await;
    shop.export("").await;
    let file = String::from_utf8(std::fs::read(&shop.file).unwrap()).unwrap();
    assert!(file.contains(from), "{file}");
    let grown = "x".repeat(to.len() - from.len());
    let file = file.replacen(from, to, 1).replacen(&grown, "", 1);
    std::fs::write(&shop.file, file).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_does_not_choose_the_program_that_is_started() {
    let (shop, there) = (Shop::new().await, computer().await);
    // It has got a program there in some other way, with everything a version has.
    let program = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let elsewhere = there.dir.path().join("theirs");
    Packages::pretend_installed(&elsewhere, &EngineId::ALIASMODE, "1", program).unwrap();
    let odd = r#""engine_version":"../../theirs/aliasmode/1""#;
    changed_by_a_stranger(&shop, r#""engine_version":"159.0""#, odd).await;
    shop.import(&there, "").await.unwrap();
    assert_eq!(shop.card(&there).await["engine_version"], "159.0");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_does_not_write_the_settings_of_tor() {
    let (shop, there) = (Shop::new().await, computer().await);
    let tor = json!({ "kind": "tor", "country": "DE" });
    let tor = ask(&shop.core, "route_create", tor).await;
    let give = json!({ "profile_id": shop.id, "patch": { "route_id": tor["id"] } });
    ask(&shop.core, "profile_update", give).await;
    let odd = r#""country":"DE}\nControlPort 9051\nLog {""#;
    changed_by_a_stranger(&shop, r#""country":"DE""#, odd).await;
    assert_eq!(shop.import(&there, "").await.unwrap_err(), "tor_country");
    assert_eq!(proxies(&there).await.len(), 0);
    let left = ask(&there, "profile_list", json!({})).await;
    assert_eq!(left["items"], json!([]));
}

/// Whatever follows a zero in the command line is lost, and the proxy stands there.
#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_does_not_take_a_browser_off_its_proxy() {
    let (shop, there) = (Shop::new().await, computer().await);
    let direct = json!({ "profile_id": shop.id, "patch": { "route_id": RouteId::DIRECT } });
    ask(&shop.core, "profile_update", direct).await;
    let geo = json!({ "profile_id": shop.id, "time_zone": "Asia/Tokyo" });
    ask(&shop.core, "fingerprint_update", geo).await;
    changed_by_a_stranger(&shop, "Asia/Tokyo", r"Asia/Tokyo\u0000").await;
    shop.import(&there, "").await.unwrap();
    let shown = json!({ "profile_id": shop.id });
    let shown = async || ask(&there, "fingerprint_get", shown.clone()).await["identity"].take();
    assert_eq!(shown().await["geo"], Value::Null);
    let fit = json!({
        "profile_ids": [shop.id], "allow_direct": true, "on_geo_mismatch": "align", "wait_s": 30,
    });
    let sessions = ask(&there, "profile_launch", fit).await;
    assert_eq!(sessions[0]["state"], "running", "{sessions}");
    assert_eq!(shown().await["geo"]["time_zone"], "Europe/Berlin");
}

/// Each browser has words of its own for its proxy, and does not hear those of the other one.
#[tokio::test(flavor = "multi_thread")]
async fn a_fingerprint_of_another_browser_opens_nothing() {
    let (shop, there) = (Shop::new().await, computer().await);
    let direct = json!({ "profile_id": shop.id, "patch": { "route_id": RouteId::DIRECT } });
    ask(&shop.core, "profile_update", direct).await;
    let other = r#""machine":{"engine":"camoucat","cores":8"#;
    changed_by_a_stranger(&shop, r#""machine":{"engine":"aliasmode""#, other).await;
    shop.import(&there, "").await.unwrap();
    let launch = json!({ "profile_ids": [shop.id], "allow_direct": true, "wait_s": 30 });
    let sessions = ask(&there, "profile_launch", launch).await;
    assert_eq!(sessions[0]["state"], "failed", "{sessions}");
    assert_eq!(sessions[0]["problem"], "internal");
}

/// Passwords come from the window only.
#[test]
fn nobody_but_the_window_moves_profiles() {
    for name in ["profile_export", "profile_import", "profile_import_look"] {
        let params = json!({ "path": "x", "profile_ids": [] });
        let refused = Command::from_json(name, params, &Caller::Cli);
        assert!(refused.is_err(), "{name}");
    }
}
