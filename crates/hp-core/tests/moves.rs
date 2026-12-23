//! A computer that goes online from elsewhere while a profile without a proxy is open.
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

async fn trouble(core: &TestCore) -> Value {
    ask(core, "session_list", json!({})).await[0]["network"]["trouble"]["problem"].take()
}

async fn until(core: &TestCore, wanted: Value) {
    let look = async {
        while trouble(core).await != wanted {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let seen = tokio::time::timeout(Duration::from_secs(20), look).await;
    assert!(seen.is_ok(), "it never was {wanted}");
}

/// The network process of the tests carries the computer away when it finds this file.
fn carry_away(core: &TestCore) {
    let folder = core
        .dir
        .path()
        .join("tor")
        .join(RouteId::DIRECT.to_string());
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("moves"), "").unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_wait_until_the_computer_is_back() {
    let core = test_core().await;
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join(hp_engines::ENGINES);
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    let new = json!({ "name": "Shop", "engine": "aliasmode" });
    let id = ask(&core, "profile_create", new).await["profiles"][0]["id"].take();
    let launch = json!({ "profile_ids": [id], "allow_direct": true });
    ask(&core, "profile_launch", launch).await;
    while ask(&core, "session_list", json!({})).await[0]["state"] != "running" {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(trouble(&core).await, Value::Null);

    // The VPN has begun anew and leads to the same place.
    carry_away(&core);
    until(&core, json!("moved")).await;
    until(&core, Value::Null).await;

    // It has broken off, and sites would see somebody else.
    core.computer_is_at([203, 0, 113, 9].into()).await;
    carry_away(&core);
    until(&core, json!("moved")).await;
    tokio::time::sleep(Duration::from_secs(12)).await;
    assert_eq!(trouble(&core).await, "moved");
    let sessions = ask(&core, "session_list", json!({})).await;
    assert_eq!(sessions[0]["state"], "running", "the browser stays open");
}
