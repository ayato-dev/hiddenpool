//! Real browsers at the other end of a channel. `HIDDENPOOL_BROWSERS` is the folder with
//! `engines`. Without a network; the windows stay beside the screen.
#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "a broken helper must fail its test"
)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hp_automation::{Driver, Language};
use hp_platform::process::{SpawnSpec, environment_without, spawn_with_channel};

const PATIENCE: Duration = Duration::from_secs(60);
/// What a window, a frame inside it and a worker say, and what a promise gives.
const SCRIPT: &str = r"(async () => {
  const frame = document.createElement('iframe');
  (document.body ?? document.documentElement).append(frame);
  const code = 'postMessage([navigator.userAgent, navigator.hardwareConcurrency])';
  const worker = new Worker(URL.createObjectURL(new Blob([code])));
  const heard = await new Promise((done, fail) => {
    worker.onmessage = event => done(event.data);
    worker.onerror = event => fail(new Error('worker: ' + event.message));
    setTimeout(() => fail(new Error('the worker is silent')), 5000);
  });
  return { window: navigator.userAgent, frame: frame.contentWindow.navigator.userAgent,
           worker: heard[0], cores: heard[1], secure: isSecureContext, x: screenX,
           at: location.href, memory: navigator.deviceMemory ?? null,
           place: (await navigator.permissions.query({ name: 'geolocation' })).state };
})()";

fn program(engine: &str, name: &str) -> PathBuf {
    fn find(folder: &Path, name: &str) -> Option<PathBuf> {
        let mut folders = Vec::new();
        for entry in std::fs::read_dir(folder).ok()?.flatten() {
            let path = entry.path();
            if path.file_name().is_some_and(|file| file == name) {
                return Some(path);
            }
            folders.extend(path.is_dir().then_some(path));
        }
        folders.iter().find_map(|folder| find(folder, name))
    }
    let browsers = PathBuf::from(std::env::var_os("HIDDENPOOL_BROWSERS").unwrap());
    find(&browsers.join("engines").join(engine), name).unwrap()
}

async fn answers(program: PathBuf, args: Vec<String>, language: Language) {
    let since = Instant::now();
    let spec = SpawnSpec {
        program,
        args: args.into_iter().map(Into::into).collect(),
        env: environment_without(|name| name.starts_with("MOZ_") || name.starts_with("PW_")),
    };
    let (child, channel) = spawn_with_channel(spec).await.unwrap();
    let driver = Driver::connect(channel, language, PATIENCE).await.unwrap();
    println!("{language:?} speaks after {:?}", since.elapsed());
    let page = driver.page().await.unwrap();
    page.go_nowhere().await.unwrap();
    let answer = page.evaluate(SCRIPT, PATIENCE).await.unwrap();
    let picture = page.picture().await.unwrap();
    assert!(picture.starts_with("iVBORw0KGgo"), "not a PNG");
    println!("{answer} after {:?}", since.elapsed());
    assert!(
        answer["window"]
            .as_str()
            .unwrap()
            .starts_with("Mozilla/5.0")
    );
    assert_eq!(
        (&answer["window"], &answer["window"]),
        (&answer["frame"], &answer["worker"])
    );
    assert_eq!(answer["secure"], true);
    let _ = driver.close().await;
    let ended = tokio::time::timeout(Duration::from_secs(20), child.process.exited()).await;
    println!("closed: {ended:?} after {:?}", since.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_answers() {
    let data = tempfile::tempdir().unwrap();
    let args = vec![
        format!("--user-data-dir={}", data.path().display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--fingerprint=07070707070707070707070707070707".into(),
        "--fingerprint-platform=windows".into(),
        "--proxy-server=socks5://127.0.0.1:9".into(),
        "--window-position=-32000,-32000".into(),
        "--remote-debugging-pipe".into(),
    ];
    answers(program("aliasmode", "chrome.exe"), args, Language::Cdp).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_answers() {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(
        data.path().join("user.js"),
        "user_pref(\"network.proxy.type\", 1);\nuser_pref(\"network.proxy.socks\", \"127.0.0.1\");\n\
         user_pref(\"network.proxy.socks_port\", 9);\n",
    )
    .unwrap();
    let args = vec![
        "-no-remote".into(),
        "-profile".into(),
        data.path().display().to_string(),
        "-wait-for-browser".into(),
        "-juggler-pipe".into(),
        "about:blank".into(),
    ];
    answers(program("camoucat", "camoufox.exe"), args, Language::Juggler).await;
}
