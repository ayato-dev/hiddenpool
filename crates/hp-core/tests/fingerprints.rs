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
    let engines = core.dir.path().join(hp_engines::ENGINES);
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

async fn core_with_a_browser() -> TestCore {
    let core = test_core().await;
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join(hp_engines::ENGINES);
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    core.computer_is_at(Ipv4Addr::new(198, 51, 100, 200)).await;
    core
}

async fn launched(core: &TestCore, id: &Value) {
    let launch = json!({ "profile_ids": [id], "allow_direct": true });
    let opened = state(core, launch).await;
    assert_eq!(opened["state"], "running", "{opened}");
    ask(core, "profile_stop", json!({ "profile_ids": [id] })).await;
    while ask(core, "session_list", json!({})).await != json!([]) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_can_be_another_device_at_every_start() {
    let core = core_with_a_browser().await;
    let profile = json!({ "name": "Many", "engine": "aliasmode", "device": "windows",
        "launch": { "new_fingerprint": true } });
    let card = ask(&core, "profile_create", profile).await["profiles"][0].take();
    assert_eq!(card["device"], "windows");
    let id = card["id"].clone();
    let get = json!({ "profile_id": id });
    let mut seeds = Vec::new();
    for _ in 0..3 {
        launched(&core, &id).await;
        let shown = ask(&core, "fingerprint_get", get.clone()).await;
        assert_eq!(shown["identity"]["device"]["kind"], "windows");
        seeds.push(shown["identity"]["seed"].clone());
    }
    seeds.dedup();
    assert_eq!(seeds.len(), 3);

    // This computer looks different too, as far as it can.
    let patch = json!({ "launch": { "new_fingerprint": true } });
    let profile = json!({ "name": "Own", "engine": "aliasmode" });
    let id = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    ask(
        &core,
        "profile_update",
        json!({ "profile_id": id, "patch": patch }),
    )
    .await;
    launched(&core, &id).await;
    let shown = ask(&core, "fingerprint_get", json!({ "profile_id": id })).await;
    assert_eq!(shown["identity"]["noise"], true);
    assert!(shown["identity"]["device"].is_null());
}

async fn refusal(core: &TestCore, name: &str, params: Value) -> String {
    match core.dispatch(ui_env(name, params)).await {
        Err(error) => format!("{error:?}"),
        Ok(reply) => panic!("{name}: {reply:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_is_put_together_put_aside_and_given_out() {
    let core = test_core().await;
    // Step by step: a laptop, and then a card nobody puts into one.
    let start = json!({ "engine": "aliasmode", "device": "windows", "model": "thinkpad-t480" });
    let laptop = ask(&core, "device_build", start.clone()).await;
    assert_eq!(laptop, ask(&core, "device_build", start).await);
    assert_eq!(laptop["parts"]["cores"], 8);
    let mut gpus = laptop["choices"]["gpus"].as_array().unwrap().iter();
    let is_wanted = |gpu: &&Value| gpu["renderer"].as_str().unwrap().contains("GTX 1080 (");
    let gpu = gpus.find(is_wanted).unwrap();
    let step = json!({ "engine": "aliasmode", "so_far": laptop["parts"], "gpu": gpu });
    let tower = ask(&core, "device_build", step).await;
    assert_eq!(tower["identity"]["device"]["gpu"], *gpu);
    assert_eq!(
        (&tower["parts"]["battery"], &tower["parts"]["model"]),
        (&json!(0), &Value::Null)
    );

    let mut preset = tower["parts"].clone();
    preset["name"] = json!("Tower");
    assert!(
        refusal(&core, "preset_create", preset.clone())
            .await
            .contains("engine")
    );
    preset["engine"] = json!("aliasmode");
    let preset = ask(&core, "preset_create", preset).await;
    assert_eq!(preset["parts"], tower["parts"]);
    assert_eq!(ask(&core, "preset_list", json!({})).await, json!([preset]));

    // Two profiles are the same computer, and nobody takes one for the other.
    let get = async |id: &Value| {
        let shown = ask(&core, "fingerprint_get", json!({ "profile_id": id })).await;
        shown["identity"].clone()
    };
    let two =
        json!({ "name": "Shop", "count": 2, "engine": "aliasmode", "preset_id": preset["id"] });
    let two = ask(&core, "profile_create", two).await["profiles"].take();
    let (one, other) = (get(&two[0]["id"]).await, get(&two[1]["id"]).await);
    assert_eq!(two[0]["device"], "windows");
    assert_eq!(
        (&one["device"], &one["machine"]),
        (&other["device"], &other["machine"])
    );
    assert_eq!(one["device"], tower["identity"]["device"]);
    assert_ne!(one["seed"], other["seed"]);
    // A preset with something changed in it.
    let changed =
        json!({ "name": "Less", "engine": "aliasmode", "preset_id": preset["id"], "memory": 8 });
    let changed = ask(&core, "profile_create", changed).await["profiles"][0]["id"].take();
    assert_eq!(get(&changed).await["machine"]["memory"], 8);

    // From a profile, and to others.
    let phone = json!({ "name": "Phone", "engine": "aliasmode", "device": "android" });
    let phone = ask(&core, "profile_create", phone).await["profiles"][0]["id"].take();
    let from = json!({ "name": "My phone", "profile_id": phone });
    let mine = ask(&core, "preset_create", from).await;
    let ids = json!([two[0]["id"], two[1]["id"]]);
    let give = json!({ "preset_id": mine["id"], "profile_ids": ids });
    assert_eq!(ask(&core, "preset_apply", give).await["count"], 2);
    let shown = ask(
        &core,
        "fingerprint_get",
        json!({ "profile_id": two[0]["id"] }),
    )
    .await;
    let given = &shown["identity"];
    assert_eq!(given["device"], get(&phone).await["device"]);
    assert_eq!(given["seed"], one["seed"]);
    assert_eq!(shown["history"][0]["reason"], "edit");

    // Another browser has other words for the same card.
    let fox = json!({ "name": "Fox", "engine": "camoucat", "preset_id": preset["id"] });
    assert!(
        refusal(&core, "profile_create", fox)
            .await
            .contains("fingerprint_browser")
    );
    let fox = json!({ "name": "Fox", "engine": "camoucat" });
    let fox = ask(&core, "profile_create", fox).await["profiles"][0]["id"].take();
    let give = json!({ "preset_id": preset["id"], "profile_ids": [phone, fox] });
    assert!(
        refusal(&core, "preset_apply", give)
            .await
            .contains("fingerprint_browser")
    );

    let rename = |name: &str| json!({ "preset_id": mine["id"], "name": name });
    assert!(
        refusal(&core, "preset_rename", rename("tower"))
            .await
            .contains("name_taken")
    );
    let renamed = ask(&core, "preset_rename", rename("Old phone")).await;
    assert_eq!(
        (&renamed["name"], &renamed["parts"]),
        (&json!("Old phone"), &mine["parts"])
    );
    ask(&core, "preset_delete", json!({ "preset_id": mine["id"] })).await;
    assert!(
        refusal(&core, "preset_rename", rename("A"))
            .await
            .contains("preset_gone")
    );
    assert_eq!(get(&phone).await["device"], device_of(&mine));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_keeps_what_the_person_has_said() {
    let core = test_core().await;
    let get = async |id: &Value| {
        let shown = ask(&core, "fingerprint_get", json!({ "profile_id": id })).await;
        shown["identity"].clone()
    };
    let fox = json!({ "name": "Fox", "engine": "camoucat", "device": "windows" });
    let id = ask(&core, "profile_create", fox).await["profiles"][0]["id"].take();
    let said = json!({ "profile_id": id, "webrtc": "off", "language": "fr-FR",
        "time_zone": "Europe/Paris", "geolocation": { "at": { "latitude": 48_856_600,
        "longitude": 2_352_200 } } });
    let old = ask(&core, "fingerprint_update", said).await["identity"].take();
    // Only Firefox can do without calls, and only it differs from this computer by itself.
    for (engine, webrtc, noise) in [
        ("camoucat", "off", false),
        ("aliasmode", "connections", true),
    ] {
        let copy = json!({ "profile_id": id, "name": engine, "engine": engine });
        let copy = get(&ask(&core, "profile_clone", copy).await["id"]).await;
        assert_ne!(copy["seed"], old["seed"]);
        assert_eq!(copy["webrtc"], webrtc);
        assert_eq!(copy["has_own_place"], true);
        assert_eq!(copy["geo"]["languages"][0], "fr-FR");
        assert_eq!(copy["geo"]["time_zone"], "Europe/Paris");
        assert_eq!(copy["geo"]["geolocation"], old["geo"]["geolocation"]);
        assert_eq!(
            copy["noise"].as_bool().unwrap_or_default(),
            noise,
            "{engine}"
        );
    }
    // What was said of the noise goes along to the same browser.
    let chrome =
        json!({ "name": "Chrome", "engine": "aliasmode", "device": "windows", "noise": false });
    let id = ask(&core, "profile_create", chrome).await["profiles"][0]["id"].take();
    let copy = ask(
        &core,
        "profile_clone",
        json!({ "profile_id": id, "name": "Copy" }),
    )
    .await;
    // What is not told of is off.
    assert!(get(&copy["id"]).await["noise"].is_null());
}

/// The device of a preset in the form a fingerprint has it.
fn device_of(preset: &Value) -> Value {
    let parts = &preset["parts"];
    json!({
        "kind": parts["device"], "model": parts["model"], "gpu": parts["gpu"],
        "density": parts["density"], "battery": parts["battery"],
        "cameras": parts["cameras"], "microphones": parts["microphones"],
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fingerprint_brought_from_elsewhere_is_read_and_applied() {
    let core = test_core().await;
    let profile = json!({ "name": "Shop", "engine": "aliasmode" });
    let id = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    let agent = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
                 Chrome/150.0.0.0 Mobile Safari/537.36";
    let read = json!({ "profile_id": id, "text": agent });
    let found = ask(&core, "fingerprint_read", read).await;
    assert_eq!(
        found,
        json!({ "edit": { "device": "android", "user_agent": "" }, "left_out": [] })
    );
    let mut edit = found["edit"].clone();
    edit["profile_id"] = id.clone();
    let shown = ask(&core, "fingerprint_update", edit).await;
    assert!(shown["user_agent"].as_str().unwrap().contains("Mobile"));
    let card = ask(&core, "profile_get", json!({ "profile_id": id })).await;
    assert_eq!(card["device"], "android");

    // A copy is another phone, not a computer and not a twin.
    let copy = json!({ "profile_id": id, "name": "Copy" });
    let copy = ask(&core, "profile_clone", copy).await;
    assert_eq!(copy["device"], "android");
    let of_copy = ask(
        &core,
        "fingerprint_get",
        json!({ "profile_id": copy["id"] }),
    )
    .await;
    assert_ne!(of_copy["identity"]["seed"], shown["identity"]["seed"]);

    let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7)";
    let read = json!({ "profile_id": id, "text": iphone });
    let found = ask(&core, "fingerprint_read", read).await;
    assert_eq!(found["edit"]["device"], "iphone");
    let fox = json!({ "name": "Fox", "engine": "camoucat" });
    let fox = ask(&core, "profile_create", fox).await["profiles"][0]["id"].take();
    let read = json!({ "profile_id": fox, "text": iphone });
    let refused = core.dispatch(ui_env("fingerprint_read", read)).await;
    assert!(format!("{refused:?}").contains("fingerprint_iphone"));
    let fox = json!({ "name": "Other fox", "engine": "camoucat", "device": "android" });
    let refused = core.dispatch(ui_env("profile_create", fox)).await;
    assert!(format!("{refused:?}").contains("fingerprint_device"));
}
