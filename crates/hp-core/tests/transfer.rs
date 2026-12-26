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
        let export = json!({
            "profile_ids": [self.id], "path": self.file, "password": password,
        });
        run(&self.core, "profile_export", export).await.unwrap()
    }

    async fn look(&self, there: &TestCore, password: &str) -> Value {
        let look = json!({ "path": self.file, "password": password });
        ask(there, "profile_import_look", look).await
    }

    async fn import(&self, there: &TestCore, password: &str) -> Result<Value, String> {
        let import = json!({
            "path": self.file, "password": password, "profile_ids": [self.id],
        });
        run(there, "profile_import", import).await
    }

    async fn card(&self, there: &TestCore) -> Value {
        ask(there, "profile_get", json!({ "profile_id": self.id })).await
    }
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

    // A second time there is nothing to bring.
    assert_eq!(
        shop.look(&there, PASSWORD).await["profiles"][0]["is_here"],
        true
    );
    assert_eq!(
        shop.import(&there, PASSWORD).await.unwrap_err(),
        "transfer_nothing"
    );
    assert_eq!(proxies(&there).await.len(), 1);
    // Nothing of the work stays on the disk.
    let left = std::fs::read_dir(there.dir.path().join("profiles/.purge"));
    assert_eq!(left.unwrap().count(), 0);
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
    let files = tempfile::tempdir().unwrap();
    let manifest = r#"{ "manifest_version": 3, "name": "Counter", "version": "1.2" }"#;
    std::fs::write(files.path().join("manifest.json"), manifest).unwrap();
    let add = json!({ "source": files.path() });
    let extension = ask(&shop.core, "extension_add", add).await;
    let set = json!({ "name": "Basics", "extension_ids": [extension["id"]] });
    let set = ask(&shop.core, "extension_set_create", set).await;
    let choose = json!({ "profile_ids": [shop.id], "add_sets": [set["id"]] });
    ask(&shop.core, "profile_extensions", choose).await;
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
    let state = kept(&there, &shop.id, "Local State").unwrap();
    let state: Value = serde_json::from_slice(&state).unwrap();
    assert_eq!(state["other"], 1);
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
