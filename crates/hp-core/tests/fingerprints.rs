//! Changing fingerprints by hand, and a computer that is not what it was.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use common::{CORES, TestCore, test_core, ui_env};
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

async fn state(core: &TestCore, launch: Value) -> Value {
    ask(core, "profile_launch", launch).await;
    loop {
        let session = ask(core, "session_list", json!({})).await[0].take();
        if !["queued", "starting"].contains(&session["state"].as_str().unwrap_or("queued")) {
            return session;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// One test for everything: the computer is the same for all of them.
#[tokio::test(flavor = "multi_thread")]
async fn a_fingerprint_is_changed_by_hand_and_by_another_computer() {
    let core = test_core().await;
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join("engines");
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    core.computer_is_at(Ipv4Addr::new(198, 51, 100, 200)).await;
    let profile = json!({ "name": "Shop", "engine": "aliasmode",
        "route_ids": [RouteId::DIRECT], "skip_direct_prompt": true });
    let id = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    let patch = json!({ "profile_id": id, "patch": { "skip_direct_prompt": true } });
    ask(&core, "profile_update", patch).await;

    let shown = ask(&core, "fingerprint_get", json!({ "profile_id": id })).await;
    assert_eq!(shown["choices"]["cores"], json!([4, 6, 8, 12, 16]));
    let edit = json!({ "profile_id": id, "cores": 16, "time_zone": "Asia/Tokyo" });
    let edited = ask(&core, "fingerprint_update", edit).await;
    assert_eq!(edited["identity"]["machine"]["cores"], 16);
    assert_eq!(edited["identity"]["has_own_place"], true);
    assert_eq!(edited["history"][0]["reason"], "edit");
    let bad = json!({ "profile_id": id, "cores": 64 });
    let refused = core.dispatch(ui_env("fingerprint_update", bad)).await;
    assert!(
        format!("{refused:?}").contains("fingerprint_cores"),
        "{refused:?}"
    );

    // What the person has chosen is not changed without a question.
    let launch = json!({ "profile_ids": [id] });
    let asked = state(&core, launch.clone()).await;
    assert_eq!(
        (&asked["state"], &asked["problem"]),
        (&json!("failed"), &json!("geo"))
    );
    let as_it_is = json!({ "profile_ids": [id], "on_geo_mismatch": "as_is" });
    let runs = state(&core, as_it_is).await;
    assert_eq!(runs["state"], "running", "{runs}");
    let open = json!({ "profile_id": id, "cores": 4 });
    let refused = core.dispatch(ui_env("fingerprint_update", open)).await;
    assert!(refused.is_err(), "an open profile was changed");
    let stop = json!({ "profile_ids": [id], "force": true });
    ask(&core, "profile_stop", stop.clone()).await;
    while ask(&core, "session_list", json!({})).await != json!([]) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // The data has moved to a smaller computer.
    CORES.store(8, Ordering::Relaxed);
    let asked = state(&core, launch).await;
    assert_eq!(asked["problem"], "computer", "{asked}");
    assert_eq!(
        asked["changes"],
        json!([{ "change": "cores", "own": 16, "real": 8 }])
    );
    let align = json!({ "profile_ids": [id], "on_computer_change": "align" });
    let runs = state(&core, align).await;
    assert_eq!(runs["state"], "running", "{runs}");
    let shown = ask(&core, "fingerprint_get", json!({ "profile_id": id })).await;
    assert_eq!(shown["identity"]["machine"]["cores"], 8);
    assert_eq!(shown["history"][0]["reason"], "computer");
    ask(&core, "profile_stop", stop).await;
}
