//! The stand (04 §12): real browsers visit sites that look for fakes. Asks the real internet
//! from this computer, so it runs only when asked: `HIDDENPOOL_BROWSERS=<the folder with
//! "engines"> HIDDENPOOL_EXE=<hiddenpool.exe> HIDDENPOOL_GEO=<the folder "geo" of its data>
//! HIDDENPOOL_STAND=<a folder for the results> cargo test -p hp-core --all-features --test stand
//! -- --ignored --test-threads 1`. The results tell the address of this computer.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stderr,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use common::{TestCore, core_with_real_browsers, ui_env};
use hp_automation::{DriveError, Driver};
use hp_domain::RouteId;
use hp_domain::command::{CommandBus as _, Reply};
use serde_json::{Value, json};

/// A name for the files, the address and how long the site thinks, in seconds.
const SITES: [(&str, &str, u64); 14] = [
    ("creepjs", "https://abrahamjuliot.github.io/creepjs/", 15),
    ("browserscan", "https://www.browserscan.net/", 15),
    (
        "browserscan-bot",
        "https://www.browserscan.net/bot-detection",
        10,
    ),
    ("pixelscan", "https://pixelscan.net/fingerprint-check", 20),
    ("iphey", "https://iphey.com/", 15),
    ("fingerprint", "https://fingerprint.com/demo/", 12),
    ("leaks-webrtc", "https://browserleaks.com/webrtc", 10),
    ("leaks-tls", "https://browserleaks.com/tls", 6),
    ("leaks-hints", "https://browserleaks.com/client-hints", 6),
    ("leaks-javascript", "https://browserleaks.com/javascript", 6),
    ("leaks-webgl", "https://browserleaks.com/webgl", 8),
    ("leaks-canvas", "https://browserleaks.com/canvas", 6),
    ("leaks-fonts", "https://browserleaks.com/fonts", 12),
    ("leaks-dns", "https://browserleaks.com/dns", 15),
];
const LOADS_IN: Duration = Duration::from_secs(40);
const ANSWERS_IN: Duration = Duration::from_secs(20);

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

async fn visit(driver: &Driver, folder: &Path, site: (&str, &str, u64)) -> Result<(), DriveError> {
    let (name, address, thinks) = site;
    let page = driver.page().await?;
    // Some sites load something for ever.
    match page.go(address, LOADS_IN).await {
        Ok(()) | Err(DriveError::Silent(_)) => {}
        Err(problem) => return Err(problem),
    }
    tokio::time::sleep(Duration::from_secs(thinks)).await;
    let text = page.evaluate("document.body.innerText", ANSWERS_IN).await?;
    let text = text.as_str().unwrap_or_default();
    std::fs::write(folder.join(format!("{name}.txt")), text).unwrap();
    let picture = page.picture().await?;
    let picture = base64::engine::general_purpose::STANDARD.decode(picture);
    std::fs::write(folder.join(format!("{name}.png")), picture.unwrap()).unwrap();
    Ok(())
}

async fn tour(engine: &str) {
    let browsers = PathBuf::from(std::env::var_os("HIDDENPOOL_BROWSERS").unwrap());
    let results = PathBuf::from(std::env::var_os("HIDDENPOOL_STAND").unwrap()).join(engine);
    let only = std::env::var("HIDDENPOOL_SITE").unwrap_or_default();
    std::fs::create_dir_all(&results).unwrap();
    let core = core_with_real_browsers(&browsers).await;
    let base = std::env::var_os("HIDDENPOOL_GEO").unwrap();
    std::fs::create_dir_all(core.dir.path().join("geo")).unwrap();
    for file in std::fs::read_dir(base).unwrap().flatten() {
        let copy = core.dir.path().join("geo").join(file.file_name());
        std::fs::copy(file.path(), copy).unwrap();
    }
    let profile = json!({ "name": "Stand", "engine": engine, "route_ids": [RouteId::DIRECT] });
    let id = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    let shown = ask(&core, "fingerprint_get", json!({ "profile_id": id })).await;
    std::fs::write(results.join("identity.json"), shown["identity"].to_string()).unwrap();
    let id = serde_json::from_value(id).unwrap();
    let toured = core.in_a_strange_browser(id, |driver| async move {
        for site in SITES.into_iter().filter(|site| site.0.contains(&only)) {
            match visit(&driver, &results, site).await {
                Ok(()) => eprintln!("{engine}: {}", site.0),
                Err(problem) => eprintln!("{engine}: {}: {problem}", site.0),
            }
        }
        Ok(())
    });
    toured.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser and asks the internet"]
async fn aliasmode_meets_those_who_look_for_fakes() {
    tour("aliasmode").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser and asks the internet"]
async fn camoucat_meets_those_who_look_for_fakes() {
    tour("camoucat").await;
}
