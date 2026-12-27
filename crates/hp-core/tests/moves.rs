//! A computer that goes online from elsewhere while a profile without a proxy is open.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

use common::{HOME, TestCore, put_base, test_core, ui_env};
use hp_domain::RouteId;
use hp_domain::command::{CommandBus as _, Reply};
use hp_domain::profile::EngineId;
use hp_engines::Packages;
use hp_fingerprint::sample::Entry;
use serde_json::{Value, json};

const AWAY: Entry = Entry {
    ip: Ipv4Addr::new(203, 0, 113, 9),
    country: "NL",
    city: "Amsterdam",
    point: (4.9, 52.37),
    network: "Example Net",
};

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

async fn session(core: &TestCore) -> Value {
    ask(core, "session_list", json!({})).await[0].take()
}

async fn until(core: &TestCore, what: &str, is_so: impl Fn(&Value) -> bool) -> Value {
    let look = async {
        loop {
            let session = session(core).await;
            if is_so(&session) {
                return session;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let seen = tokio::time::timeout(Duration::from_secs(40), look).await;
    seen.unwrap_or_else(|_| panic!("never: {what}"))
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
    put_base(core.dir.path(), &[HOME, AWAY]);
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
    until(&core, "it opens", |session| {
        session["network"]["trouble"].is_null()
    })
    .await;

    // The VPN of the computer has broken off, and sites would see somebody else.
    core.shows(AWAY.ip).await;
    carry_away(&core);
    let cut = until(&core, "it is cut", |session| !session["cut"].is_null()).await;
    assert_eq!(cut["cut"]["why"], "moved");
    assert_eq!(cut["cut"]["place"]["country"], "NL");
    assert_eq!(cut["state"], "running", "the browser stays open");
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!session(&core).await["cut"].is_null());

    // It is on again, and this computer has another address in its network.
    carry_away(&core);
    core.shows(HOME.ip).await;
    until(&core, "it goes on", |session| session["cut"].is_null()).await;
}
