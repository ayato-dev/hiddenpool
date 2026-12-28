//! A fingerprint checks itself in a browser of its own.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::Path;
use std::time::Duration;

use common::{TestCore, test_core, ui_env};
use hp_domain::RouteId;
use hp_domain::command::{CommandBus as _, Reply};
use hp_domain::profile::EngineId;
use hp_engines::Packages;
use serde_json::{Value, json};

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

async fn profile(core: &TestCore, name: &str) -> Value {
    let new = json!({ "name": name, "engine": "aliasmode", "route_ids": [RouteId::DIRECT] });
    let id = ask(core, "profile_create", new).await["profiles"][0]["id"].take();
    json!({ "profile_id": id })
}

async fn checked(core: &TestCore, id: &Value) -> Value {
    ask(core, "fingerprint_check", id.clone()).await;
    loop {
        let shown = ask(core, "fingerprint_get", id.clone()).await;
        if shown["checking"]["state"] != "running" {
            return shown;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn wrong(shown: &Value) -> Vec<&str> {
    let findings = shown["checked"]["findings"].as_array().unwrap().iter();
    let wrong = findings.filter(|finding| finding["outcome"] != "fine");
    wrong
        .map(|finding| finding["aspect"].as_str().unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_check_tells_what_a_page_sees_and_leaves_nothing_behind() {
    let core = test_core().await;
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join(hp_engines::ENGINES);
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();

    let honest = profile(&core, "Honest").await;
    let before = ask(&core, "fingerprint_get", honest.clone()).await;
    let shown = checked(&core, &honest).await;
    assert_eq!(wrong(&shown), Vec::<&str>::new(), "{shown}");
    // Looking changes nothing.
    assert_eq!(shown["identity"], before["identity"]);
    let profiles = core.dir.path().join("profiles");
    assert!(
        !profiles
            .join(honest["profile_id"].as_str().unwrap())
            .exists()
    );
    let purge = profiles.join(".purge");
    let is_empty = || std::fs::read_dir(&purge).is_ok_and(|mut folders| folders.next().is_none());
    while !is_empty() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Neither does it take the memory such a profile works in on a Mac.
    let new = json!({ "name": "Honest", "engine": "aliasmode", "kind": "disposable" });
    let id = ask(&core, "profile_create", new).await["profiles"][0]["id"].take();
    let shown = checked(&core, &json!({ "profile_id": id })).await;
    assert_eq!(wrong(&shown), Vec::<&str>::new(), "{shown}");
    while !is_empty() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Another fingerprint has not been checked yet.
    let renew = json!({ "profile_ids": [honest["profile_id"]] });
    ask(&core, "fingerprint_regenerate", renew).await;
    let shown = ask(&core, "fingerprint_get", honest).await;
    assert!(shown.get("checked").is_none(), "{shown}");

    // An open profile is not touched, and an own folder is not in the way.
    let open = profile(&core, "Open").await;
    let ids = json!({ "profile_ids": [open["profile_id"]], "allow_direct": true });
    ask(&core, "profile_launch", ids).await;
    let state = async || ask(&core, "session_list", json!({})).await[0]["state"].take();
    while state().await != "running" {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let shown = checked(&core, &open).await;
    assert_eq!(wrong(&shown), Vec::<&str>::new(), "{shown}");
    assert_eq!(state().await, "running");

    let vanishes = profile(&core, "Vanishes").await;
    let shown = checked(&core, &vanishes).await;
    assert_eq!(shown["checking"]["problem"]["problem"], "silent", "{shown}");

    let liar = profile(&core, "Lies").await;
    let shown = checked(&core, &liar).await;
    assert_eq!(wrong(&shown), ["time_zone"], "{shown}");

    let refuses = profile(&core, "Refuses").await;
    let shown = checked(&core, &refuses).await;
    assert_eq!(
        shown["checking"]["problem"]["problem"], "refused",
        "{shown}"
    );
}
