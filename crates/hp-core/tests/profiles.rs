#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::PathBuf;
use std::time::Duration;

use common::{TestCore, cli_env, core_in, next_event, test_core, test_core_with_events, ui_env};
use hp_core::TestHooks;
use hp_domain::command::{CommandBus as _, Reply};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::event::CoreEvent;
use hp_domain::identity::{Geo, Geolocation};
use hp_domain::profile::{EngineId, ProfileCard};
use hp_engines::Packages;
use serde_json::{Value, json};

async fn ask(core: &TestCore, name: &str, params: Value) -> Result<Value, CommandError> {
    match core.dispatch(ui_env(name, params)).await? {
        Reply::Done(value) => Ok(value),
        Reply::Started(_) => panic!("{name} is answered at once"),
    }
}

async fn create(core: &TestCore, name: &str, count: u32) -> Vec<ProfileCard> {
    let params = json!({ "name": name, "count": count, "engine": "aliasmode" });
    let mut answer = ask(core, "profile_create", params).await.unwrap();
    serde_json::from_value(answer["profiles"].take()).unwrap()
}

async fn names(core: &TestCore, params: Value) -> Vec<String> {
    let answer = ask(core, "profile_list", params).await.unwrap();
    let mut names: Vec<String> = answer["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

fn folder(core: &TestCore, card: &ProfileCard) -> PathBuf {
    core.dir.path().join("profiles").join(card.id.to_string())
}

#[tokio::test]
async fn a_profile_is_created_found_and_everybody_hears_of_it() {
    let (core, mut events) = test_core_with_events().await;
    let created = create(&core, "Shop", 2).await;
    let version = created[0].engine_version.as_ref().unwrap();
    assert_eq!(version.as_str(), "159.0");
    assert_eq!(
        next_event(&mut events).await,
        CoreEvent::ProfilesChanged { revision: 1 }
    );
    assert_eq!(names(&core, json!({})).await, ["Shop 1", "Shop 2"]);
    assert_eq!(
        names(&core, json!({ "query": "name:=\"shop 2\"" })).await,
        ["Shop 2"]
    );
    let bad = ask(&core, "profile_list", json!({ "query": "grup:x" }))
        .await
        .unwrap_err();
    assert_eq!(bad.code, ErrorCode::ValidationError);
}

#[tokio::test]
async fn a_request_outside_the_limits_is_refused_with_its_reason() {
    let core = test_core().await;
    let too_many: Vec<String> = (0..21).map(|n| format!("https://a.b/{n}")).collect();
    for (params, reason) in [
        (json!({ "count": 0 }), "count_out_of_range"),
        (json!({ "count": 501 }), "count_out_of_range"),
        (json!({ "engine": "netscape" }), "engine_unknown"),
        (json!({ "engine_version": "42.0" }), "engine_unknown"),
        (
            json!({ "launch": { "startup": { "pages": too_many } } }),
            "start_pages_out_of_range",
        ),
    ] {
        let mut request = json!({ "name": "A", "engine": "aliasmode" });
        for (key, value) in params.as_object().unwrap() {
            request[key] = value.clone();
        }
        let refused = ask(&core, "profile_create", request).await.unwrap_err();
        assert_eq!(refused.message.args["reason"], reason, "{params}");
    }
    assert_eq!(names(&core, json!({})).await, [""; 0]);
}

#[tokio::test]
async fn a_new_profile_may_have_an_older_version_that_is_still_here() {
    let core = test_core().await;
    let engines = core.dir.path().join(hp_engines::ENGINES);
    let program = std::env::current_exe().unwrap();
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "150.0", &program).unwrap();
    let old = json!({ "name": "Old", "engine": "aliasmode", "engine_version": "150.0" });
    let made = ask(&core, "profile_create", old).await.unwrap();
    assert_eq!(made["profiles"][0]["engine_version"], "150.0");
}

#[tokio::test]
async fn a_copy_with_another_engine_gets_the_version_of_that_engine() {
    let core = test_core().await;
    let source = create(&core, "Shop", 1).await.remove(0);
    let copy = |params: Value| {
        let mut request = json!({ "profile_id": source.id, "name": "Copy" });
        for (key, value) in params.as_object().unwrap() {
            request[key] = value.clone();
        }
        ask(&core, "profile_clone", request)
    };
    let same = copy(json!({})).await.unwrap();
    assert_eq!(same["engine_version"], "159.0");
    assert_ne!(same["id"], json!(source.id));
    let other = copy(json!({ "engine": "camoucat", "kind": "disposable" }))
        .await
        .unwrap();
    assert_eq!(other["engine_version"], "158.0");
    assert_eq!(other["kind"], "disposable");
}

#[tokio::test]
async fn a_disposable_profile_does_not_remember_where_it_has_been() {
    let core = test_core().await;
    for (kind, place) in [
        ("persistent", "Asia/Tokyo"),
        // That of this computer, as for a new one.
        ("disposable", "Europe/Berlin"),
    ] {
        let new = json!({ "name": "Shop", "engine": "aliasmode", "kind": kind });
        let mut made = ask(&core, "profile_create", new).await.unwrap();
        let card: ProfileCard = serde_json::from_value(made["profiles"][0].take()).unwrap();
        let there = Geo {
            languages: vec!["ja-JP".to_owned()],
            time_zone: "Asia/Tokyo".to_owned(),
            geolocation: Geolocation::Exit,
        };
        core.store.identities().fit(card.id, there).await.unwrap();
        let again = json!({ "profile_ids": [card.id] });
        ask(&core, "fingerprint_regenerate", again).await.unwrap();
        let (now, _) = core.store.identities().get(card.id).await.unwrap();
        assert_eq!(now.geo.unwrap().time_zone, place, "{kind}");
    }
}

#[tokio::test]
async fn deleting_for_good_takes_the_data_along() {
    let core = test_core().await;
    let cards = create(&core, "Shop", 2).await;
    for card in &cards {
        std::fs::create_dir_all(folder(&core, card).join("browser")).unwrap();
        std::fs::write(folder(&core, card).join("browser/Cookies"), [0; 1000]).unwrap();
    }
    let both = json!({ "profile_ids": [cards[0].id, cards[1].id] });
    let size = ask(&core, "profile_data_size", both.clone()).await.unwrap();
    assert_eq!(size["bytes"], 2000);

    // Outside the bin nothing is deleted.
    let purged = ask(&core, "profile_purge", both.clone()).await.unwrap();
    assert_eq!(purged, json!({ "count": 0, "kept": 0 }));

    ask(&core, "profile_trash", both).await.unwrap();
    assert_eq!(
        names(&core, json!({ "in_trash": true })).await,
        ["Shop 1", "Shop 2"]
    );
    let purged = ask(&core, "trash_empty", json!({})).await.unwrap();
    assert_eq!(purged, json!({ "count": 2, "kept": 0 }));
    assert_eq!(names(&core, json!({ "in_trash": true })).await, [""; 0]);
    for card in &cards {
        assert!(!folder(&core, card).exists());
    }
}

#[tokio::test]
async fn a_profile_taken_out_of_the_bin_during_a_purge_keeps_its_data() {
    let core = test_core().await;
    let card = create(&core, "Shop", 1).await.remove(0);
    let cookies = folder(&core, &card).join("browser/Cookies");
    std::fs::create_dir_all(cookies.parent().unwrap()).unwrap();
    std::fs::write(&cookies, "cookies").unwrap();
    let ids = json!({ "profile_ids": [card.id] });
    ask(&core, "profile_trash", ids.clone()).await.unwrap();

    // It is out of the bin before the purge gets to the database, and after it has looked.
    let hold = core.store.hold_writer_for_test().await;
    let send = |name: &str| {
        let (core, request) = (core.core.clone(), ui_env(name, ids.clone()));
        tokio::spawn(async move { core.dispatch(request).await })
    };
    let queued = async |wanted| {
        while core.store.queued_for_test() < wanted {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let restored = send("profile_restore");
    queued(1).await;
    let purged = send("profile_purge");
    queued(2).await;
    assert!(!cookies.exists());
    hold.release().await;
    restored.await.unwrap().unwrap();
    let Reply::Done(purged) = purged.await.unwrap().unwrap() else {
        panic!("it is answered at once")
    };
    assert_eq!(purged, json!({ "count": 0, "kept": 0 }));
    assert_eq!(names(&core, json!({})).await, ["Shop"]);
    assert_eq!(std::fs::read(&cookies).unwrap(), b"cookies");
}

/// What a crash has left of an import or a check.
#[tokio::test]
async fn leftovers_of_the_last_time_go_at_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let left = dir.path().join("profiles/.purge/check-1");
    std::fs::create_dir_all(left.join("data")).unwrap();
    let _core = core_in(dir, TestHooks::default()).await;
    let goes = async {
        while left.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), goes)
        .await
        .unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn a_profile_whose_files_are_in_use_stays_in_the_bin() {
    let core = test_core().await;
    let cards = create(&core, "Shop", 2).await;
    let locked = folder(&core, &cards[0]);
    std::fs::create_dir_all(&locked).unwrap();
    let file = std::fs::File::create(locked.join("Cookies")).unwrap();
    let both = json!({ "profile_ids": [cards[0].id, cards[1].id] });
    ask(&core, "profile_trash", both.clone()).await.unwrap();

    let purged = ask(&core, "profile_purge", both).await.unwrap();
    assert_eq!(purged, json!({ "count": 1, "kept": 1 }));
    assert_eq!(names(&core, json!({ "in_trash": true })).await, ["Shop 1"]);
    assert!(locked.join("Cookies").exists());

    drop(file);
    ask(&core, "trash_empty", json!({})).await.unwrap();
    assert!(!locked.exists());
}

#[tokio::test]
async fn the_command_line_needs_yes_to_throw_away() {
    let core = test_core().await;
    let card = create(&core, "Shop", 1).await.remove(0);
    let request = || cli_env("profile_trash", json!({ "profile_ids": [card.id] }));
    let refused = core.dispatch(request()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ConfirmationRequired);
    let mut confirmed = request();
    confirmed.confirmed = true;
    core.dispatch(confirmed).await.unwrap();
}

async fn fingerprint(core: &TestCore, card: &ProfileCard) -> Value {
    let params = json!({ "profile_id": card.id });
    ask(core, "fingerprint_get", params).await.unwrap()
}

#[tokio::test]
async fn a_fingerprint_is_this_computer_seen_through_a_seed() {
    let core = test_core().await;
    let params = json!({ "name": "Shop", "engine": "camoucat" });
    let mut answer = ask(&core, "profile_create", params).await.unwrap();
    let cards: Vec<ProfileCard> = serde_json::from_value(answer["profiles"].take()).unwrap();
    let shown = fingerprint(&core, &cards[0]).await;
    let identity = &shown["identity"];
    assert_eq!(
        identity["os"],
        json!({ "family": "windows", "version": "11" })
    );
    assert_eq!(identity["screen"], json!({ "width": 2048, "height": 1152 }));
    assert_eq!(identity["geo"]["time_zone"], "Europe/Berlin");
    // Sites are asked about like in every browser, and hear only of the place of the proxy.
    assert_eq!(identity["geo"]["geolocation"], "exit");
    assert_eq!(identity["machine"]["engine"], "camoucat");
    assert_eq!(identity["machine"]["fonts"], json!(["Arial", "Segoe UI"]));
    assert_eq!(identity["seed"].as_str().unwrap().len(), 32);
}

#[tokio::test]
async fn a_new_fingerprint_can_be_taken_back() {
    let core = test_core().await;
    let cards = create(&core, "Shop", 2).await;
    let before = fingerprint(&core, &cards[0]).await;
    let ids: Vec<_> = cards.iter().map(|card| card.id).collect();
    let changed = ask(
        &core,
        "fingerprint_regenerate",
        json!({ "profile_ids": ids }),
    )
    .await
    .unwrap();
    assert_eq!(changed["count"], 2);
    let after = fingerprint(&core, &cards[0]).await;
    assert_ne!(after["identity"]["seed"], before["identity"]["seed"]);

    let request = json!({ "profile_id": ids[0], "history_id": after["history"][0]["id"] });
    let restored = ask(&core, "fingerprint_restore", request.clone())
        .await
        .unwrap();
    assert_eq!(restored["identity"], before["identity"]);
    let again = ask(&core, "fingerprint_restore", request)
        .await
        .unwrap_err();
    assert_eq!(again.message.args["reason"], "history_gone");
}

#[tokio::test]
async fn a_copy_has_a_fingerprint_of_its_own_for_its_own_browser() {
    let core = test_core().await;
    let card = create(&core, "Shop", 1).await.remove(0);
    let request = json!({ "profile_id": card.id, "name": "Copy", "engine": "camoucat" });
    let copy = ask(&core, "profile_clone", request).await.unwrap();
    let copy: ProfileCard = serde_json::from_value(copy).unwrap();
    let (old, new) = (
        fingerprint(&core, &card).await,
        fingerprint(&core, &copy).await,
    );
    assert_ne!(old["identity"]["seed"], new["identity"]["seed"]);
    assert_eq!(old["identity"]["machine"]["engine"], "aliasmode");
    assert_eq!(new["identity"]["machine"]["engine"], "camoucat");
}

#[tokio::test]
async fn a_browser_that_profiles_need_is_not_deleted() {
    let core = test_core().await;
    let versions = ask(&core, "engine_list", json!({})).await.unwrap();
    assert_eq!(versions.as_array().unwrap().len(), 2);
    assert_eq!(versions[0]["engine"], "aliasmode");
    assert_eq!(versions[0]["state"], "available");
    assert_eq!(versions[0]["profiles"], 0);

    let cards = create(&core, "Shop", 2).await;
    ask(
        &core,
        "profile_trash",
        json!({ "profile_ids": [cards[0].id] }),
    )
    .await
    .unwrap();
    let versions = ask(&core, "engine_list", json!({})).await.unwrap();
    // The one in the bin may come back.
    assert_eq!(versions[0]["profiles"], 2);
    let version = |engine: &str, version: &str| json!({ "engine": engine, "version": version });
    for (request, code) in [
        (version("aliasmode", "159.0"), ErrorCode::EngineInUse),
        (version("camoucat", "158.0"), ErrorCode::EngineNotInstalled),
    ] {
        let refused = ask(&core, "engine_remove", request).await.unwrap_err();
        assert_eq!(refused.code, code);
    }
    let unknown = ask(&core, "engine_install", version("camoucat", "1"))
        .await
        .unwrap_err();
    assert_eq!(unknown.message.args["reason"], "engine_unknown");
}
