//! Profiles whose browser is still on its way, or not as it should be.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{TestCore, cli_env, core_after, core_with_index, ui_env};
use hp_core::EngineIndex;
use hp_domain::ProfileId;
use hp_domain::command::{CommandBus as _, Envelope, OperationOutcome, Reply};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::profile::EngineId;
use hp_domain::session::{LaunchProblem, Session, SessionState};
use hp_engines::Packages;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::sync::watch;
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

const MISSING: SessionState = SessionState::Failed(LaunchProblem::NotInstalled);

/// The made-up browser in an archive.
fn archive() -> (Vec<u8>, usize) {
    let browser = std::fs::read(env!("CARGO_BIN_EXE_fake-browser")).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let as_it_is = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .unix_permissions(0o755);
    zip.start_file("browser.exe", as_it_is).unwrap();
    zip.write_all(&browser).unwrap();
    (zip.finish().unwrap().into_inner(), browser.len())
}

/// A core that gets `AliasMode` 159.0 from a server of ours, and what lets the server send the
/// second half of the file.
async fn core_with_shop() -> (TestCore, watch::Sender<bool>) {
    let (archive, unpacked) = archive();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/browser.zip", listener.local_addr().unwrap());
    let hash = hp_platform::digits::hex(&Sha256::digest(&archive));
    let size = archive.len();
    let (lets, held) = watch::channel(false);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (archive, mut held) = (archive.clone(), held.clone());
            tokio::spawn(async move {
                let _ = stream.read(&mut [0; 8192]).await;
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n");
                let (first, second) = archive.split_at(size / 2);
                // The other side may hang up at any time.
                let _ = stream.write_all(&[head.as_bytes(), first].concat()).await;
                let _ = held.wait_for(|goes_on| *goes_on).await;
                let _ = stream.write_all(second).await;
            });
        }
    });
    let file = json!({
        "url": url, "size": size, "sha256": hash, "archive_root": "",
        "executable": "browser.exe", "unpacked_size": unpacked, "entries": 1,
    });
    (core_with_index(index_of("159.0", &file)).await, lets)
}

/// A list with nothing but this version of `AliasMode`.
fn index_of(version: &str, file: &Value) -> EngineIndex {
    let index = json!({ "schema": 1, "components": [{
        "id": "aliasmode", "name": "AliasMode", "based_on": "Chromium", "version": version,
        "browser_version": version, "recommended": true, "license": "MIT",
        "source_url": "https://example.invalid", "platforms": { hp_engines::PLATFORM: file },
    }] });
    EngineIndex::parse(&index.to_string()).unwrap()
}

async fn send(core: &TestCore, envelope: Envelope) -> Result<Value, CommandError> {
    match core.dispatch(envelope).await? {
        Reply::Done(value) => Ok(value),
        Reply::Started(started) => panic!("{started:?}"),
    }
}

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    send(core, ui_env(name, params)).await.unwrap()
}

/// Does something with the only browser there is.
async fn engine(core: &TestCore, command: &str) -> Result<Value, CommandError> {
    let params = json!({ "engine": "aliasmode", "version": "159.0" });
    send(core, ui_env(command, params)).await
}

async fn create(core: &TestCore, count: u32) -> Vec<ProfileId> {
    create_on(core, count, None).await
}

/// Without a `version` it is the one new profiles get.
async fn create_on(core: &TestCore, count: u32, version: Option<&str>) -> Vec<ProfileId> {
    let params = json!({
        "name": "Shop", "count": count, "engine": "aliasmode", "engine_version": version,
    });
    let created = ask(core, "profile_create", params).await;
    let cards = created["profiles"].as_array().unwrap().iter();
    let id = |card: &Value| serde_json::from_value(card["id"].clone()).unwrap();
    cards.map(id).collect()
}

fn launching(ids: &[ProfileId]) -> Value {
    json!({ "profile_ids": ids, "allow_direct": true })
}

/// The person presses "Open".
async fn open(core: &TestCore, ids: &[ProfileId]) {
    ask(core, "profile_launch", launching(ids)).await;
}

async fn state(core: &TestCore, id: ProfileId) -> Option<SessionState> {
    let sessions = ask(core, "session_list", json!({})).await;
    let sessions: Vec<Session> = serde_json::from_value(sessions).unwrap();
    let mut own = sessions.into_iter().filter(|s| s.profile_id == id);
    own.next().map(|session| session.state)
}

/// Waits for a state; `None` is a closed profile.
async fn until(
    core: &TestCore,
    id: ProfileId,
    wanted: impl Fn(Option<&SessionState>) -> bool,
) -> Option<SessionState> {
    for _ in 0..1000 {
        let state = state(core, id).await;
        if wanted(state.as_ref()) {
            return state;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("still {:?}", state(core, id).await);
}

async fn until_is(core: &TestCore, id: ProfileId, wanted: Option<SessionState>) {
    until(core, id, |state| state == wanted.as_ref()).await;
}

async fn until_runs(core: &TestCore, id: ProfileId) {
    let runs = |state: Option<&SessionState>| matches!(state, Some(SessionState::Running { .. }));
    until(core, id, runs).await;
}

async fn until_installed(core: &TestCore) {
    for _ in 0..1000 {
        let versions = ask(core, "engine_list", json!({})).await;
        if versions[0]["state"] == "installed" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the browser does not come");
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_opens_a_profile_in_the_window_waits_for_its_browser() {
    let (core, lets) = core_with_shop().await;
    let ids = create(&core, 4).await;
    engine(&core, "engine_install").await.unwrap();
    let (waiting, given_up, of_agent) = (&ids[..2], ids[2], ids[3]);
    open(&core, &ids[..3]).await;
    for id in &ids[..3] {
        until_is(&core, *id, Some(SessionState::AwaitsBrowser)).await;
    }
    ask(&core, "profile_stop", json!({ "profile_ids": [given_up] })).await;
    until_is(&core, given_up, None).await;

    // Everybody else is told at once, as if nothing were on its way.
    let envelope = cli_env("profile_launch", launching(&[of_agent]));
    send(&core, envelope).await.unwrap();
    until_is(&core, of_agent, Some(MISSING)).await;

    lets.send_replace(true);
    for id in waiting {
        until_runs(&core, *id).await;
    }
    assert_eq!(state(&core, given_up).await, None);
    // Nothing is wrong with it any more, but nobody waits for it either.
    until_is(&core, of_agent, None).await;
    open(&core, &[of_agent]).await;
    until_runs(&core, of_agent).await;
    ask(&core, "profile_stop", json!({ "profile_ids": ids })).await;
    for id in ids {
        until_is(&core, id, None).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_opens_when_the_browser_does_not_come() {
    let (core, lets) = core_with_shop().await;
    let id = create(&core, 1).await[0];
    for stops in ["engine_pause", "engine_cancel"] {
        engine(&core, "engine_install").await.unwrap();
        open(&core, &[id]).await;
        until_is(&core, id, Some(SessionState::AwaitsBrowser)).await;
        engine(&core, stops).await.unwrap();
        until_is(&core, id, Some(MISSING)).await;
    }
    // It comes after all, and the profile waits for a press again.
    lets.send_replace(true);
    engine(&core, "engine_install").await.unwrap();
    until_installed(&core).await;
    until_is(&core, id, None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_forgets_that_its_browser_was_not_in_order() {
    let (core, lets) = core_with_shop().await;
    lets.send_replace(true);
    let id = create(&core, 1).await[0];
    let check = json!({ "profile_id": id });
    let checking = async || {
        let shown = ask(&core, "fingerprint_get", check.clone()).await;
        shown["checking"]["problem"]["problem"].clone()
    };
    open(&core, &[id]).await;
    until_is(&core, id, Some(MISSING)).await;
    ask(&core, "fingerprint_check", check.clone()).await;
    while checking().await != "not_installed" {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    engine(&core, "engine_install").await.unwrap();
    until_is(&core, id, None).await;
    assert_eq!(checking().await, Value::Null);

    let engines = core.dir.path().join(hp_engines::ENGINES);
    let program = engines.join("aliasmode/159.0/browser.exe");
    std::fs::write(&program, "something else").unwrap();
    open(&core, &[id]).await;
    let damaged = SessionState::Failed(LaunchProblem::Damaged);
    until_is(&core, id, Some(damaged.clone())).await;
    // A look at the files finds the same, and changes nothing.
    engine(&core, "engine_check").await.unwrap();
    while ask(&core, "engine_list", json!({})).await[0]["state"] != "failed" {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(state(&core, id).await, Some(damaged));
    engine(&core, "engine_install").await.unwrap();
    until_is(&core, id, None).await;
    open(&core, &[id]).await;
    until_runs(&core, id).await;
    ask(&core, "profile_stop", json!({ "profile_ids": [id] })).await;
    until_is(&core, id, None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_goes_only_when_no_profile_can_miss_it() {
    let (core, lets) = core_with_shop().await;
    lets.send_replace(true);
    let id = create(&core, 1).await[0];
    engine(&core, "engine_install").await.unwrap();
    until_installed(&core).await;
    let refused = engine(&core, "engine_remove").await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::EngineInUse);
    open(&core, &[id]).await;
    until_runs(&core, id).await;
    let ids = json!({ "profile_ids": [id] });
    ask(&core, "profile_stop", ids.clone()).await;
    until_is(&core, id, None).await;

    ask(&core, "profile_trash", ids.clone()).await;
    ask(&core, "profile_purge", ids).await;
    engine(&core, "engine_remove").await.unwrap();
    // The next one finds out by itself that it is gone, and that it is back.
    let id = create(&core, 1).await[0];
    open(&core, &[id]).await;
    until_is(&core, id, Some(MISSING)).await;
    engine(&core, "engine_install").await.unwrap();
    until_is(&core, id, None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_start_of_the_program_remembers_no_waiting_and_no_failure() {
    let (core, _lets) = core_with_shop().await;
    let ids = create(&core, 2).await;
    open(&core, &ids[..1]).await;
    until_is(&core, ids[0], Some(MISSING)).await;
    engine(&core, "engine_install").await.unwrap();
    open(&core, &ids[1..]).await;
    until_is(&core, ids[1], Some(SessionState::AwaitsBrowser)).await;
    let quit = core.dispatch(ui_env("app_quit", json!({}))).await;
    let Ok(Reply::Started(quit)) = quit else {
        panic!("{quit:?}")
    };
    let ended = core.wait(quit.op_id, Duration::from_secs(40)).await;
    ended.unwrap();

    let TestCore { dir, keychain, .. } = core;
    let core = core_after(dir, keychain).await;
    assert_eq!(ask(&core, "session_list", json!({})).await, json!([]));
    open(&core, &ids).await;
    for id in ids {
        until_is(&core, id, Some(MISSING)).await;
    }
}

/// A core of another program: the next one has only `AliasMode` 159.0 in its list.
async fn core_that_knows(version: &str) -> TestCore {
    let file = json!({
        "url": "https://example.invalid/browser.zip", "size": 1, "sha256": "0".repeat(64),
        "archive_root": "", "executable": "browser.exe", "unpacked_size": 1, "entries": 1,
    });
    core_with_index(index_of(version, &file)).await
}

const OLD: &str = "150.0";
const PASSWORD: &str = "seven quiet lamps under water";

fn put_browser(core: &TestCore, version: &str) -> PathBuf {
    let engines = core.dir.path().join(hp_engines::ENGINES);
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, version, browser).unwrap();
    engines.join("aliasmode").join(version).join("browser.exe")
}

async fn next_start(core: TestCore) -> TestCore {
    let TestCore { dir, keychain, .. } = core;
    core_after(dir, keychain).await
}

async fn version_of(core: &TestCore, id: ProfileId) -> Value {
    ask(core, "profile_get", json!({ "profile_id": id })).await["engine_version"].take()
}

/// The program looks at its profiles after the start, while others ask it already.
async fn until_pinned(core: &TestCore, id: ProfileId, version: &str) {
    for _ in 0..500 {
        if version_of(core, id).await == version {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("still {}", version_of(core, id).await);
}

async fn seal(core: &TestCore, id: ProfileId) {
    let seal = json!({ "profile_ids": [id], "password": PASSWORD });
    ask(core, "profile_seal", seal).await;
    until_is(core, id, None).await;
}

/// Answers with the version the password shows.
async fn unlock(core: &TestCore, id: ProfileId) -> Value {
    let unlock = json!({ "profile_ids": [id], "password": PASSWORD });
    ask(core, "profile_unlock", unlock).await["profiles"][0]["engine_version"].take()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_leaves_a_version_nobody_can_bring() {
    let core = core_that_knows(OLD).await;
    let ids = create(&core, 2).await;
    assert_eq!(version_of(&core, ids[0]).await, OLD);
    ask(&core, "profile_trash", json!({ "profile_ids": [ids[1]] })).await;

    let core = next_start(core).await;
    until_pinned(&core, ids[0], "159.0").await;
    let in_bin = ask(&core, "profile_list", json!({ "in_trash": true })).await;
    assert_eq!(in_bin["items"][0]["engine_version"], "159.0");
    put_browser(&core, "159.0");
    open(&core, &ids[..1]).await;
    until_runs(&core, ids[0]).await;
    ask(&core, "profile_stop", json!({ "profile_ids": [ids[0]] })).await;
    until_is(&core, ids[0], None).await;
}

/// An older browser would damage what a newer one has written.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_of_a_newer_program_waits_for_it() {
    let newer = core_that_knows("160.0").await;
    let id = create(&newer, 1).await[0];
    let core = next_start(newer).await;
    open(&core, &[id]).await;
    let ahead = SessionState::Failed(LaunchProblem::NewerBrowser);
    until_is(&core, id, Some(ahead.clone())).await;
    assert_eq!(version_of(&core, id).await, "160.0");

    // It was here once and is broken: this program cannot bring it again either.
    std::fs::write(put_browser(&core, "160.0"), "nothing").unwrap();
    let core = next_start(core).await;
    open(&core, &[id]).await;
    until_is(&core, id, Some(ahead)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_locked_profile_leaves_it_when_its_password_is_given() {
    let core = core_that_knows(OLD).await;
    let ids = create(&core, 2).await;
    for id in &ids {
        seal(&core, *id).await;
    }
    let core = next_start(core).await;
    assert_eq!(version_of(&core, ids[0]).await, "");
    assert_eq!(unlock(&core, ids[0]).await, "159.0");
    // It is written down behind the password.
    let core = next_start(core).await;
    assert_eq!(version_of(&core, ids[0]).await, "");
    assert_eq!(unlock(&core, ids[0]).await, "159.0");

    // So does one that loses its password without having been unlocked.
    let core = next_start(core).await;
    let unseal = json!({ "profile_ids": [ids[1]], "password": PASSWORD });
    ask(&core, "profile_unseal", unseal).await;
    until_is(&core, ids[1], None).await;
    assert_eq!(version_of(&core, ids[1]).await, "159.0");
}

/// Profiles of an older browser that is still here, next to the 159.0 of the list.
async fn create_old(core: &TestCore, count: u32) -> Vec<ProfileId> {
    put_browser(core, OLD);
    create_on(core, count, Some(OLD)).await
}

async fn update(core: &TestCore, ids: &[ProfileId]) -> Value {
    ask(
        core,
        "profile_update_browser",
        json!({ "profile_ids": ids }),
    )
    .await
}

fn told(updated: usize, waiting: usize, locked: usize) -> Value {
    json!({ "updated": updated, "waiting": waiting, "locked": locked })
}

#[tokio::test(flavor = "multi_thread")]
async fn profiles_of_an_older_browser_go_on_to_the_newest_one() {
    let core = common::test_core().await;
    let ids = create_old(&core, 5).await;
    let [chosen, closed, in_bin, opened, locked] = ids[..] else {
        panic!("{ids:?}")
    };
    // Nobody is left with a browser that is not here.
    let everybody = ui_env("profile_update_browser", json!({}));
    let refused = send(&core, everybody).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::EngineNotInstalled);
    put_browser(&core, "159.0");

    assert_eq!(update(&core, &[chosen]).await, told(1, 0, 0));
    assert_eq!(version_of(&core, chosen).await, "159.0");
    assert_eq!(version_of(&core, closed).await, OLD);

    ask(&core, "profile_trash", json!({ "profile_ids": [in_bin] })).await;
    open(&core, &[opened]).await;
    until_runs(&core, opened).await;
    seal(&core, locked).await;
    ask(&core, "profile_lock", json!({ "profile_ids": [locked] })).await;
    // Whoever has it already is not counted.
    assert_eq!(update(&core, &[]).await, told(2, 1, 1));
    assert_eq!(version_of(&core, closed).await, "159.0");
    let bin = ask(&core, "profile_list", json!({ "in_trash": true })).await;
    assert_eq!(bin["items"][0]["engine_version"], "159.0");
    assert_eq!(version_of(&core, opened).await, OLD);
    assert_eq!(unlock(&core, locked).await, OLD);
    assert_eq!(update(&core, &[locked]).await, told(1, 0, 0));

    ask(&core, "profile_stop", json!({ "profile_ids": [opened] })).await;
    until_is(&core, opened, None).await;
    assert_eq!(version_of(&core, opened).await, "159.0");
    let nobody_needs = json!({ "engine": "aliasmode", "version": OLD });
    ask(&core, "engine_remove", nobody_needs).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_goes_back_to_an_older_browser() {
    let newer = core_that_knows("160.0").await;
    put_browser(&newer, "160.0");
    let id = create(&newer, 1).await[0];
    let core = next_start(newer).await;
    put_browser(&core, "159.0");
    assert_eq!(update(&core, &[id]).await, told(0, 0, 0));
    assert_eq!(version_of(&core, id).await, "160.0");
}

#[tokio::test(flavor = "multi_thread")]
async fn profiles_wait_for_the_newest_browser_while_it_is_on_its_way() {
    let (core, lets) = core_with_shop().await;
    let ids = create_old(&core, 2).await;
    engine(&core, "engine_install").await.unwrap();
    assert_eq!(update(&core, &ids).await, told(0, 2, 0));
    // The old one opens until then.
    open(&core, &ids[..1]).await;
    until_runs(&core, ids[0]).await;
    lets.send_replace(true);
    until_pinned(&core, ids[1], "159.0").await;
    assert_eq!(version_of(&core, ids[0]).await, OLD);
    ask(&core, "profile_stop", json!({ "profile_ids": [ids[0]] })).await;
    until_is(&core, ids[0], None).await;
    assert_eq!(version_of(&core, ids[0]).await, "159.0");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_start_of_the_program_remembers_who_waits_for_the_newest_browser() {
    let (core, _lets) = core_with_shop().await;
    let id = create_old(&core, 1).await[0];
    engine(&core, "engine_install").await.unwrap();
    assert_eq!(update(&core, &[id]).await, told(0, 1, 0));
    ask(
        &core,
        "engine_cancel",
        json!({ "engine": "aliasmode", "version": "159.0" }),
    )
    .await;
    put_browser(&core, "159.0");
    let core = next_start(core).await;
    until_pinned(&core, id, "159.0").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_locked_meanwhile_gets_the_newest_browser_with_its_password() {
    let (core, lets) = core_with_shop().await;
    let ids = create_old(&core, 2).await;
    for id in &ids {
        seal(&core, *id).await;
    }
    engine(&core, "engine_install").await.unwrap();
    assert_eq!(update(&core, &ids).await, told(0, 2, 0));
    ask(&core, "profile_lock", json!({ "profile_ids": ids })).await;
    lets.send_replace(true);
    until_installed(&core).await;
    assert_eq!(unlock(&core, ids[0]).await, "159.0");
    let core = next_start(core).await;
    assert_eq!(unlock(&core, ids[1]).await, "159.0");
}

/// Whoever is changed at the start is held for a moment, and nobody erases what is held.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_crash_has_left_of_a_disposable_profile_is_erased_before_it_gets_the_newest_browser()
{
    let (core, _lets) = core_with_shop().await;
    put_browser(&core, OLD);
    let new = json!({
        "name": "Leaves", "count": 20, "engine": "aliasmode", "engine_version": OLD,
        "kind": "disposable",
    });
    let created = ask(&core, "profile_create", new).await["profiles"].take();
    let id = |card: &Value| serde_json::from_value(card["id"].clone()).unwrap();
    let ids: Vec<ProfileId> = created.as_array().unwrap().iter().map(id).collect();
    engine(&core, "engine_install").await.unwrap();
    assert_eq!(update(&core, &ids).await, told(0, 20, 0));
    engine(&core, "engine_cancel").await.unwrap();
    // It would change them itself as soon as the browser is there.
    core.dispatch(ui_env("app_quit", json!({}))).await.unwrap();
    core.shutdown_signal().wait().await;
    put_browser(&core, "159.0");
    let left = |id| core.dir.path().join(format!("profiles/{id}"));
    let left: Vec<PathBuf> = ids.iter().map(left).collect();
    for folder in &left {
        std::fs::create_dir_all(folder.join("browser")).unwrap();
    }
    let core = next_start(core).await;
    for id in ids {
        until_pinned(&core, id, "159.0").await;
    }
    for folder in left {
        assert!(!folder.exists());
    }
}

/// It is no browser that has its data then.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_on_its_way_into_a_file_gets_the_newest_browser_after_that() {
    let core = common::test_core().await;
    let id = create_old(&core, 1).await[0];
    put_browser(&core, "159.0");
    let data = core.dir.path().join(format!("profiles/{id}/browser"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("large"), vec![7; 48 << 20]).unwrap();
    let file = core.dir.path().join("shop.hiddenpool");
    let export = json!({ "path": file, "profile_ids": [id], "password": PASSWORD });
    core.dispatch(ui_env("profile_export", export))
        .await
        .unwrap();
    let is_moving =
        |state: Option<&SessionState>| matches!(state, Some(SessionState::Moving { .. }));
    until(&core, id, is_moving).await;
    assert_eq!(update(&core, &[id]).await, told(0, 1, 0));
    until_pinned(&core, id, "159.0").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_begins_with_the_newest_browser() {
    let core = common::test_core().await;
    let id = create_old(&core, 1).await[0];
    let copy = json!({ "profile_id": id, "name": "Copy" });
    let copy = ask(&core, "profile_clone", copy).await;
    assert_eq!(copy["engine_version"], "159.0");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_out_of_a_file_leaves_it_as_well() {
    let old = core_that_knows(OLD).await;
    let ids = create(&old, 2).await;
    seal(&old, ids[1]).await;
    let path = old.dir.path().join("shops.hiddenpool");
    let there = common::test_core().await;
    let file = json!({ "path": path, "profile_ids": ids, "password": PASSWORD });
    for (core, command) in [(&old, "profile_export"), (&there, "profile_import")] {
        let Ok(Reply::Started(started)) = core.dispatch(ui_env(command, file.clone())).await else {
            panic!("{command} does not start")
        };
        let ended = core.wait(started.op_id, Duration::from_secs(60)).await;
        let is_done = matches!(ended, Ok(OperationOutcome::Succeeded(_)));
        assert!(is_done, "{command}: {ended:?}");
    }
    assert_eq!(version_of(&there, ids[0]).await, "159.0");
    assert_eq!(unlock(&there, ids[1]).await, "159.0");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_is_still_here_keeps_its_profiles_until_it_breaks() {
    let core = core_that_knows(OLD).await;
    let id = create(&core, 1).await[0];
    let program = put_browser(&core, OLD);
    let core = next_start(core).await;
    open(&core, &[id]).await;
    until_runs(&core, id).await;
    ask(&core, "profile_stop", json!({ "profile_ids": [id] })).await;
    until_is(&core, id, None).await;
    assert_eq!(version_of(&core, id).await, OLD);

    // An antivirus has taken it, and there is nowhere to get it from again.
    std::fs::remove_file(program).unwrap();
    let core = next_start(core).await;
    until_pinned(&core, id, "159.0").await;
}
