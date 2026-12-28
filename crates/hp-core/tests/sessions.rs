//! Profiles that open and close, with a real program in the place of the browser.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{TestCore, core_in, core_with, portable_env, test_core, ui_env};
use hp_core::TestHooks;
use hp_domain::RouteId;
use hp_domain::command::{CommandBus as _, Reply};
use hp_domain::error::{CommandError, ErrorCode};
#[cfg(windows)]
use hp_domain::memory::InMemory;
use hp_domain::profile::{EngineId, ProfileCard};
#[cfg(windows)]
use hp_domain::session::SealProblem;
use hp_domain::session::{LaunchProblem, Session, SessionState};
use hp_engines::Packages;
#[cfg(windows)]
use hp_platform::memory::{Keeper, offer, uncover};
use hp_platform::process::{Process, SpawnSpec, environment_without, spawn};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;

async fn ask(core: &TestCore, name: &str, params: Value) -> Result<Value, CommandError> {
    match core.dispatch(ui_env(name, params)).await? {
        Reply::Done(value) => Ok(value),
        Reply::Started(started) => {
            let outcome = core.wait(started.op_id, Duration::from_secs(40)).await?;
            Ok(json!(format!("{outcome:?}")))
        }
    }
}

/// `AliasMode` is the made-up browser; Camoucat is not there.
async fn core_with_browser() -> TestCore {
    with_browser(test_core().await)
}

/// The program that should become the network is not there.
async fn core_without_network() -> TestCore {
    let dir = tempfile::tempdir().unwrap();
    let mut env = portable_env(dir.path());
    env.exe = dir.path().join("nothing.exe");
    with_browser(core_with(dir, env, TestHooks::default()).await)
}

fn with_browser(core: TestCore) -> TestCore {
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join(hp_engines::ENGINES);
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    core
}

/// Where the made-up browser is.
fn program(core: &TestCore) -> PathBuf {
    let engines = core.dir.path().join(hp_engines::ENGINES);
    engines.join("aliasmode/159.0/browser.exe")
}

async fn create(core: &TestCore, params: Value) -> Vec<ProfileCard> {
    let mut answer = ask(core, "profile_create", params).await.unwrap();
    serde_json::from_value(answer["profiles"].take()).unwrap()
}

async fn one(core: &TestCore, name: &str) -> ProfileCard {
    create(core, json!({ "name": name, "engine": "aliasmode" }))
        .await
        .remove(0)
}

async fn launch(core: &TestCore, card: &ProfileCard) {
    let params = json!({ "profile_ids": [card.id], "allow_direct": true });
    ask(core, "profile_launch", params).await.unwrap();
}

async fn stop(core: &TestCore, card: &ProfileCard, force: bool) {
    let params = json!({ "profile_ids": [card.id], "force": force });
    ask(core, "profile_stop", params).await.unwrap();
}

async fn sessions(core: &TestCore) -> Vec<Session> {
    let answer = ask(core, "session_list", json!({})).await.unwrap();
    serde_json::from_value(answer).unwrap()
}

async fn state(core: &TestCore, card: &ProfileCard) -> Option<SessionState> {
    let sessions = sessions(core).await.into_iter();
    let mut own = sessions.filter(|session| session.profile_id == card.id);
    own.next().map(|session| session.state)
}

/// Waits for a state; `None` is a closed profile.
async fn until(
    core: &TestCore,
    card: &ProfileCard,
    wanted: impl Fn(Option<&SessionState>) -> bool,
) -> Option<SessionState> {
    for _ in 0..1000 {
        let state = state(core, card).await;
        if wanted(state.as_ref()) {
            return state;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{}: still {:?}", card.name, state(core, card).await);
}

/// The browsers the next start of the program would look for.
fn written_down(core: &TestCore) -> Vec<Value> {
    let file = std::fs::read(core.dir.path().join("run/state.json"));
    let state: Value = serde_json::from_slice(&file.unwrap_or_default()).unwrap_or_default();
    state["sessions"].as_array().cloned().unwrap_or_default()
}

fn runs(state: Option<&SessionState>) -> bool {
    matches!(state, Some(SessionState::Running { .. }))
}

async fn failure(core: &TestCore, card: &ProfileCard) -> LaunchProblem {
    launch(core, card).await;
    let failed = |state: Option<&SessionState>| matches!(state, Some(SessionState::Failed(_)));
    match until(core, card, failed).await {
        Some(SessionState::Failed(problem)) => problem,
        other => panic!("{other:?}"),
    }
}

async fn read(core: &TestCore, card: &ProfileCard) -> ProfileCard {
    let answer = ask(core, "profile_get", json!({ "profile_id": card.id })).await;
    serde_json::from_value(answer.unwrap()).unwrap()
}

fn data(core: &TestCore, card: &ProfileCard) -> PathBuf {
    let profiles = core.dir.path().join("profiles");
    profiles.join(card.id.to_string()).join("browser")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_opens_and_closes() {
    let core = core_with_browser().await;
    let card = one(&core, "Shop").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    let args = std::fs::read_to_string(data(&core, &card).join("args.txt")).unwrap();
    assert!(args.contains(r#""timezone":"Europe/Berlin""#), "{args}");
    assert!(answers(port(&core, &card)).await);
    // Asking for an open one again changes nothing.
    launch(&core, &card).await;
    assert_eq!(sessions(&core).await.len(), 1);
    let found = ask(&core, "profile_list", json!({ "query": "state:running" })).await;
    assert_eq!(found.unwrap()["items"].as_array().unwrap().len(), 1);

    let closed = one(&core, "Closed").await;
    for name in ["profile_trash", "fingerprint_regenerate"] {
        let ids = json!({ "profile_ids": [closed.id, card.id] });
        let refused = ask(&core, name, ids).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::ProfileRunning, "{name}");
        assert_eq!(refused.message.args["profile_id"], card.id.to_string());
    }

    stop(&core, &card, false).await;
    until(&core, &card, |state| state.is_none()).await;
    let port = port(&core, &card);
    assert!(!answers(port).await, "the entrance is still open");
    let card = read(&core, &card).await;
    assert!(card.last_launch_at.unwrap() <= card.last_stop_at.unwrap());
    ask(&core, "profile_trash", json!({ "profile_ids": [card.id] }))
        .await
        .unwrap();
    let gone = ask(&core, "profile_launch", json!({ "profile_ids": [card.id] })).await;
    assert_eq!(gone.unwrap_err().code, ErrorCode::ProfileInTrash);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_the_person_closes_is_simply_closed() {
    let core = core_with_browser().await;
    let card = one(&core, "Leaves").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    until(&core, &card, |state| state.is_none()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_that_does_not_open_tells_why() {
    let core = core_with_browser().await;
    let refuses = one(&core, "Refuses").await;
    assert_eq!(
        failure(&core, &refuses).await,
        LaunchProblem::Refused {
            reason: "the seed is not to my taste".to_owned()
        }
    );
    let vanishes = one(&core, "Vanishes").await;
    assert_eq!(failure(&core, &vanishes).await, LaunchProblem::NoWindow);
    let crashes = one(&core, "Crashes").await;
    // A program tells a Mac only the last byte.
    let code = if cfg!(windows) { 0xC000_0005 } else { 5 };
    let crashed = LaunchProblem::Crashed { code };
    assert_eq!(failure(&core, &crashes).await, crashed);
    let absent = json!({ "name": "A", "engine": "camoucat" });
    let absent = create(&core, absent).await.remove(0);
    assert_eq!(failure(&core, &absent).await, LaunchProblem::NotInstalled);

    // Pressing "close" on a failure forgets it; a new start forgets it as well.
    stop(&core, &refuses, false).await;
    assert_eq!(state(&core, &refuses).await, None);
    assert_eq!(failure(&core, &crashes).await, crashed);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_program_is_not_started() {
    let core = core_with_browser().await;
    let card = one(&core, "Shop").await;
    let program = program(&core);
    let mut bytes = std::fs::read(&program).unwrap();
    bytes.push(0);
    std::fs::write(&program, bytes).unwrap();
    assert_eq!(failure(&core, &card).await, LaunchProblem::Damaged);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stubborn_browser_is_ended_only_by_force() {
    let core = core_with_browser().await;
    let card = one(&core, "Stubborn").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    stop(&core, &card, false).await;
    let closing = |state: Option<&SessionState>| {
        matches!(state, Some(SessionState::Closing { stuck: false }))
    };
    until(&core, &card, closing).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(closing(state(&core, &card).await.as_ref()));
    stop(&core, &card, true).await;
    until(&core, &card, |state| state.is_none()).await;
}

/// A page asks whether to leave, and the person closes the window only later. A Mac lets the
/// browser go on without any.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_that_stays_ends_with_its_last_window() {
    let core = core_with_browser().await;
    let card = one(&core, "Stays").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    stop(&core, &card, false).await;
    until(&core, &card, |state| state.is_none()).await;
}

/// It has a window, and nobody speaks through its channel.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_that_does_not_listen_can_be_closed() {
    let core = core_with_browser().await;
    let card = one(&core, "Deaf").await;
    let managed = json!({
        "profile_ids": [card.id], "allow_direct": true, "launch_mode": "managed",
    });
    ask(&core, "profile_launch", managed).await.unwrap();
    let begun = data(&core, &card).join("args.txt");
    while !begun.exists() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(state(&core, &card).await, Some(SessionState::Starting));
    let since = std::time::Instant::now();
    stop(&core, &card, false).await;
    until(&core, &card, |state| state.is_none()).await;
    assert!(since.elapsed() < Duration::from_secs(5));
    assert!(is_free(&data(&core, &card)));
}

/// It is asked for between the look at the profile and its way to the bin.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_on_its_way_to_the_bin_does_not_open() {
    let core = core_with_browser().await;
    let card = one(&core, "Shop").await;
    let hold = core.store.hold_writer_for_test().await;
    let trash = ui_env("profile_trash", json!({ "profile_ids": [card.id] }));
    let trashed = {
        let core = core.core.clone();
        tokio::spawn(async move { core.dispatch(trash).await })
    };
    while core.store.queued_for_test() == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    launch(&core, &card).await;
    hold.release().await;
    trashed.await.unwrap().unwrap();
    assert_eq!(state(&core, &card).await, None);
    assert!(read(&core, &card).await.deleted_at.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_asks_what_was_wrong_with_a_profile_in_the_bin() {
    let core = core_with_browser().await;
    let vanishes = one(&core, "Vanishes").await;
    failure(&core, &vanishes).await;
    // The check goes on in the meantime, and it is going to fail.
    let own = json!({ "profile_id": vanishes.id });
    ask(&core, "fingerprint_check", own.clone()).await.unwrap();
    let ids = json!({ "profile_ids": [vanishes.id] });
    ask(&core, "profile_trash", ids.clone()).await.unwrap();
    assert_eq!(sessions(&core).await, []);
    tokio::time::sleep(Duration::from_secs(3)).await;
    ask(&core, "profile_restore", ids).await.unwrap();
    let shown = ask(&core, "fingerprint_get", own).await.unwrap();
    assert!(shown.get("checking").is_none(), "{shown}");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_few_browsers_start_at_once_and_waiting_can_be_given_up() {
    let core = core_with_browser().await;
    let cards = create(
        &core,
        json!({ "name": "Slow", "count": 6, "engine": "aliasmode" }),
    )
    .await;
    let ids: Vec<_> = cards.iter().map(|card| card.id).collect();
    ask(
        &core,
        "profile_launch",
        json!({ "profile_ids": ids, "allow_direct": true }),
    )
    .await
    .unwrap();
    let count = |all: &[Session], wanted: &SessionState| {
        all.iter()
            .filter(|session| session.state == *wanted)
            .count()
    };
    let mut all = Vec::new();
    for _ in 0..500 {
        all = sessions(&core).await;
        if count(&all, &SessionState::Starting) == 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(count(&all, &SessionState::Starting), 4, "{all:?}");
    assert_eq!(count(&all, &SessionState::Queued), 2, "{all:?}");
    ask(&core, "profile_stop", json!({ "profile_ids": ids }))
        .await
        .unwrap();
    for card in &cards {
        until(&core, card, |state| state.is_none()).await;
        assert_eq!(state(&core, card).await, None);
    }
}

/// Whoever has nothing to do with these proxies opens at once, and those behind one of them hear
/// of it together.
#[tokio::test(flavor = "multi_thread")]
async fn silent_proxies_keep_no_other_profile_from_opening() {
    let core = core_with_browser().await;
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = silent.local_addr().unwrap();
    tokio::spawn(async move {
        let mut callers = Vec::new();
        while let Ok(caller) = silent.accept().await {
            callers.push(caller);
        }
    });
    let lines = (0..4).map(|ix| format!("socks5://user{ix}:word@{address}"));
    let list = json!({ "text": lines.collect::<Vec<_>>().join("\n") });
    let routes = ask(&core, "route_import", list).await.unwrap()["lines"].take();
    let routes = routes.as_array().unwrap().iter();
    let routes: Vec<_> = routes.map(|line| line["route_id"].clone()).collect();
    let new = json!({ "name": "Behind", "engine": "aliasmode", "count": 8, "route_ids": routes });
    let behind = create(&core, new).await;
    let shop = one(&core, "Shop").await;

    let since = std::time::Instant::now();
    let ids: Vec<_> = behind.iter().map(|card| card.id).collect();
    let all = json!({ "profile_ids": ids });
    ask(&core, "profile_launch", all).await.unwrap();
    launch(&core, &shop).await;
    until(&core, &shop, runs).await;
    assert!(since.elapsed() < Duration::from_secs(8));
    let failed = |state: Option<&SessionState>| {
        matches!(
            state,
            Some(SessionState::Failed(LaunchProblem::Proxy { .. }))
        )
    };
    for card in &behind {
        until(&core, card, failed).await;
    }
    assert!(since.elapsed() < Duration::from_secs(25));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_outlives_a_crash_and_is_found_again() {
    let core = core_with_browser().await;
    let card = one(&core, "Shop").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    // The first core knows nothing of the second one, as after a crash.
    let TestCore { dir, core: old, .. } = core;
    let core = core_in(dir, TestHooks::default()).await;
    assert!(runs(state(&core, &card).await.as_ref()));
    assert!(answers(port(&core, &card)).await);
    // Its data are taken, whoever asks.
    stop(&core, &card, false).await;
    until(&core, &card, |state| state.is_none()).await;
    drop(old);
    // Nothing is left to be found.
    let core = core_in(core.dir, TestHooks::default()).await;
    assert_eq!(sessions(&core).await, []);
}

/// The network and the storage of a browser are processes of their own.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_found_again_is_closed_only_when_its_helpers_have_written_everything() {
    let core = core_with_browser().await;
    let card = one(&core, "Helped").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    let TestCore { dir, core: old, .. } = core;
    let core = core_in(dir, TestHooks::default()).await;
    assert!(runs(state(&core, &card).await.as_ref()));
    stop(&core, &card, false).await;
    until(&core, &card, |state| state.is_none()).await;
    assert!(data(&core, &card).join("late.txt").exists());
    drop(old);
}

/// "Relaunch" in the settings of the browser. The new one would have no network.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_that_begins_anew_goes_on_in_its_profile() {
    let open = async |name| {
        let core = core_with_browser().await;
        let card = one(&core, name).await;
        launch(&core, &card).await;
        until(&core, &card, runs).await;
        (core, card)
    };
    let (core, card) = open("Relaunches").await;
    goes_on_after_a_relaunch(&core, &card).await;

    // With a crash of the program in between. Nothing of the first one lives on, or it would go on
    // with the browser as well.
    let program = Runtime::new().unwrap();
    let opened = program.spawn(async move { open("Relaunches later").await });
    let (core, card) = opened.await.unwrap();
    program.shutdown_background();
    let core = core_in(core.dir, TestHooks::default()).await;
    until(&core, &card, runs).await;
    goes_on_after_a_relaunch(&core, &card).await;
}

async fn goes_on_after_a_relaunch(core: &TestCore, card: &ProfileCard) {
    let first = port(core, card);
    std::fs::write(data(core, card).join("relaunch"), "").unwrap();
    until(core, card, |state| !runs(state)).await;
    until(core, card, runs).await;
    assert!(!lives_anew(core, card), "{}", card.name);
    let args = std::fs::read_to_string(data(core, card).join("args.txt")).unwrap();
    assert!(args.contains("--restore-last-session"), "{args}");
    assert_ne!(port(core, card), first);
    assert!(answers(port(core, card)).await);
    stop(core, card, false).await;
    until(core, card, |state| state.is_none()).await;
}

/// Whether the browser runs that has begun anew by itself.
fn lives_anew(core: &TestCore, card: &ProfileCard) -> bool {
    let new = std::fs::read_to_string(data(core, card).join("anew.txt")).unwrap();
    Process::open(new.parse().unwrap()).is_some()
}

/// The person has pressed "Relaunch" and closed the profile before the browser was back.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_that_begins_anew_in_a_closed_profile_ends() {
    let core = core_with_browser().await;
    let card = one(&core, "Returns").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    stop(&core, &card, false).await;
    until(&core, &card, |state| state.is_none()).await;
    assert!(!lives_anew(&core, &card));
    assert!(is_free(&data(&core, &card)));
}

/// The program that shows a document from the browser.
#[cfg(windows)]
async fn reader(core: &TestCore, card: &ProfileCard) -> Process {
    let told = data(core, card).join("reader.txt");
    loop {
        let pid = std::fs::read_to_string(&told).unwrap_or_default();
        if let Ok(pid) = pid.parse() {
            return Process::open(pid).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// It may ask whether to save what the person has written. A Mac starts such programs itself.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn a_document_opened_from_a_browser_stays_open_without_it() {
    for (launch_mode, is_found_again) in [("normal", false), ("normal", true), ("managed", false)] {
        let mut core = core_with_browser().await;
        let card = one(&core, "Reads").await;
        let launch = json!({
            "profile_ids": [card.id], "allow_direct": true, "launch_mode": launch_mode,
        });
        ask(&core, "profile_launch", launch).await.unwrap();
        until(&core, &card, runs).await;
        let reader = reader(&core, &card).await;
        let mut before = None;
        if is_found_again {
            let TestCore { dir, core: old, .. } = core;
            before = Some(old);
            core = core_in(dir, TestHooks::default()).await;
        }
        let since = std::time::Instant::now();
        stop(&core, &card, false).await;
        until(&core, &card, |state| state.is_none()).await;
        assert!(since.elapsed() < Duration::from_secs(5), "{launch_mode}");
        assert!(is_free(&data(&core, &card)));
        // Whatever it was told would have reached it by now.
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(reader.exit_code(), None, "{launch_mode}, {is_found_again}");
        reader.terminate().unwrap();
        drop(before);
    }
}

/// It lies among the data, so they cannot go before it is closed.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn a_disposable_profile_is_erased_when_the_document_from_it_is_closed() {
    let core = core_with_browser().await;
    let card = disposable(&core, "Reads").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    let reader = reader(&core, &card).await;
    stop(&core, &card, false).await;
    let held = SessionState::Failed(LaunchProblem::NotErased);
    until(&core, &card, |state| state == Some(&held)).await;
    assert_eq!(failure(&core, &card).await, LaunchProblem::NotErased);
    reader.terminate().unwrap();
    until(&core, &card, |state| state.is_none()).await;
    assert!(!data(&core, &card).exists());
}

/// Tor may need minutes to find its way again.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_found_again_can_be_closed_while_its_network_begins() {
    for (name, force) in [("Shop", false), ("Stubborn", true)] {
        let core = core_with_browser().await;
        let card = one(&core, name).await;
        launch(&core, &card).await;
        until(&core, &card, runs).await;
        let way = core
            .dir
            .path()
            .join("tor")
            .join(RouteId::DIRECT.to_string());
        std::fs::write(way.join("stuck"), "").unwrap();
        crash_the_network(&core).await;
        let TestCore { dir, core: old, .. } = core;
        let core = core_in(dir, TestHooks::default()).await;
        assert!(runs(state(&core, &card).await.as_ref()));
        let since = std::time::Instant::now();
        stop(&core, &card, force).await;
        until(&core, &card, |state| state.is_none()).await;
        assert!(since.elapsed() < Duration::from_secs(5), "{name}");
        drop(old);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_without_a_window_yet_outlives_a_crash_too() {
    let core = core_with_browser().await;
    let card = one(&core, "Slow").await;
    launch(&core, &card).await;
    while written_down(&core).is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!runs(state(&core, &card).await.as_ref()));
    let TestCore { dir, core: old, .. } = core;
    let core = core_in(dir, TestHooks::default()).await;
    assert!(runs(state(&core, &card).await.as_ref()));
    stop(&core, &card, true).await;
    until(&core, &card, |state| state.is_none()).await;
    drop(old);
}

/// The only port the browser was told about.
fn port(core: &TestCore, card: &ProfileCard) -> u16 {
    let args = std::fs::read_to_string(data(core, card).join("args.txt")).unwrap();
    let proxies: Vec<&str> = args
        .lines()
        .filter_map(|arg| arg.strip_prefix("--proxy-server=socks5://127.0.0.1:"))
        .collect();
    assert_eq!(proxies.len(), 1, "{args}");
    proxies[0].parse().unwrap()
}

/// Whether somebody speaks `SOCKS5` there.
async fn answers(port: u16) -> bool {
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)).await else {
        return false;
    };
    let mut hello = [0; 2];
    stream.write_all(&[5, 1, 0]).await.is_ok()
        && stream.read_exact(&mut hello).await.is_ok()
        && hello == [5, 0]
}

/// The network processes the core knows about.
fn workers(core: &TestCore) -> Vec<Process> {
    let state = std::fs::read(core.dir.path().join("run/state.json")).unwrap();
    let state: Value = serde_json::from_slice(&state).unwrap();
    let workers = state["workers"].as_array().unwrap().iter();
    workers
        .filter_map(|worker| Process::open(worker["process"]["pid"].as_u64()?.try_into().ok()?))
        .collect()
}

/// Ends the network process as a crash would and waits until it is gone.
async fn crash_the_network(core: &TestCore) {
    let worker = workers(core).remove(0);
    worker.terminate().unwrap();
    worker.exited().await.unwrap();
}

/// K4: the browser goes on, and its port leads to the same place again.
#[tokio::test(flavor = "multi_thread")]
async fn the_network_gets_up_on_the_same_ports() {
    let core = core_with_browser().await;
    let cards = [one(&core, "Shop").await, one(&core, "Bank").await];
    for card in &cards {
        launch(&core, card).await;
        until(&core, card, runs).await;
    }
    let ports = cards.each_ref().map(|card| port(&core, card));
    assert_ne!(ports[0], ports[1]);
    assert_eq!(workers(&core).len(), 1, "one way needs one process");

    crash_the_network(&core).await;
    for port in ports {
        let again = async {
            while !answers(port).await {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(15), again)
            .await
            .unwrap();
    }
    for card in &cards {
        assert!(runs(state(&core, card).await.as_ref()));
        stop(&core, card, true).await;
        until(&core, card, |state| state.is_none()).await;
    }
    ask(&core, "app_quit", json!({})).await.unwrap();
    assert_eq!(workers(&core).len(), 0, "a process nobody needs");
}

/// K4: somebody else is at the port now, so the browser must not go on.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_does_not_talk_to_whoever_took_its_port() {
    let core = core_with_browser().await;
    let card = one(&core, "Shop").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    let port = port(&core, &card);
    let worker = workers(&core).remove(0);
    worker.terminate().unwrap();
    let thief = loop {
        if let Ok(thief) = std::net::TcpListener::bind(("127.0.0.1", port)) {
            break thief;
        }
    };
    let failed = |state: Option<&SessionState>| matches!(state, Some(SessionState::Failed(_)));
    let ended = until(&core, &card, failed).await;
    assert_eq!(ended, Some(SessionState::Failed(LaunchProblem::PortTaken)));
    drop(thief);
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    stop(&core, &card, true).await;
    until(&core, &card, |state| state.is_none()).await;
}

/// Its network does not stay up.
async fn falls_for_good(core: &TestCore) {
    loop {
        if let Some(worker) = workers(core).pop() {
            let _ = worker.terminate();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// It asks the person something, and they do not answer: it goes on working all the while.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_that_does_not_close_is_ended_when_its_network_is_lost() {
    let core = core_with_browser().await;
    let card = one(&core, "Stubborn").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    stop(&core, &card, false).await;
    tokio::select! {
        // The person wanted it closed, so nothing has gone wrong.
        _ = until(&core, &card, |state| state.is_none()) => {}
        () = falls_for_good(&core) => {}
    }
    assert!(is_free(&data(&core, &card)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_network_that_does_not_stay_up_ends_the_browser() {
    let core = core_with_browser().await;
    let card = one(&core, "Shop").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    let failed = |state: Option<&SessionState>| matches!(state, Some(SessionState::Failed(_)));
    let ended = tokio::select! {
        ended = until(&core, &card, failed) => ended,
        () = falls_for_good(&core) => None,
    };
    assert_eq!(
        ended,
        Some(SessionState::Failed(LaunchProblem::NetworkLost))
    );
}

/// K5: no network, no browser.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_does_not_start_before_its_network() {
    let core = core_without_network().await;
    let card = one(&core, "Shop").await;
    assert_eq!(failure(&core, &card).await, LaunchProblem::NoNetwork);
    assert!(
        !data(&core, &card).join("args.txt").exists(),
        "it did start"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn data_somebody_else_works_with_are_left_alone() {
    let core = core_with_browser().await;
    let card = one(&core, "Shop").await;
    let folder = data(&core, &card);
    std::fs::create_dir_all(&folder).unwrap();
    let mut arguments = std::ffi::OsString::from("--user-data-dir=");
    arguments.push(&folder);
    let somebody = SpawnSpec {
        program: program(&core),
        args: vec![arguments],
        env: environment_without(|_| false),
    };
    let somebody = spawn(somebody, false).await.unwrap();
    while !folder.join("args.txt").exists() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(failure(&core, &card).await, LaunchProblem::InUse);
    somebody.job.terminate().unwrap();
    somebody.process.exited().await.unwrap();
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    stop(&core, &card, true).await;
    until(&core, &card, |state| state.is_none()).await;
}

/// Nobody knows then whether an extension would lead the browser past its proxy.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_whose_settings_somebody_holds_does_not_open() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let core = core_with_browser().await;
    let card = one(&core, "Shop").await;
    let settings = data(&core, &card).join("Default/Secure Preferences");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, "{}").unwrap();
    let held = std::fs::File::options()
        .read(true)
        .share_mode(0)
        .open(settings);
    let busy = LaunchProblem::NotOpened(SealProblem::Busy);
    assert_eq!(failure(&core, &card).await, busy);
    drop(held);
    launch(&core, &card).await;
    until(&core, &card, runs).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disposable_profile_begins_from_nothing_each_time() {
    let core = core_with_browser().await;
    let card = json!({ "name": "Leaves", "engine": "aliasmode", "kind": "disposable" });
    let card = create(&core, card).await.remove(0);
    let mut seeds = Vec::new();
    for _ in 0..2 {
        launch(&core, &card).await;
        until(&core, &card, runs).await;
        let old = data(&core, &card).join("history.txt");
        assert!(!old.exists());
        std::fs::write(&old, b"x").unwrap();
        assert!(is_off_the_disk(&core, &card).await);
        let args = std::fs::read_to_string(data(&core, &card).join("args.txt")).unwrap();
        let machine: Value = serde_json::from_str(args.lines().last().unwrap()).unwrap();
        seeds.push(machine["id"].clone());
        until(&core, &card, |state| state.is_none()).await;
        // "Erase" means now, not at the next start.
        assert!(!data(&core, &card).exists());
    }
    assert_ne!(seeds[0], seeds[1]);
}

#[cfg(target_os = "macos")]
#[allow(clippy::unused_async, reason = "on Windows it asks another process")]
async fn is_off_the_disk(core: &TestCore, card: &ProfileCard) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    let disk = |folder: &Path| std::fs::metadata(folder).unwrap().dev();
    disk(&data(core, card)) != disk(core.dir.path())
}

/// Where the driver is not, everything is on the disk.
#[cfg(windows)]
async fn is_off_the_disk(core: &TestCore, card: &ProfileCard) -> bool {
    let folder = data(core, card);
    let keeper = Keeper::over(folder.parent().unwrap()).await;
    offer(core.dir.path()) != InMemory::Yes || keeper.is_some()
}

/// The files of an open profile are gone, whatever has ended the process with them.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_that_has_lost_its_files_is_closed_and_the_person_hears_it() {
    let core = core_with_browser().await;
    if offer(core.dir.path()) != InMemory::Yes {
        return;
    }
    let card = disposable(&core, "Shop").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    uncover(data(&core, &card).parent().unwrap()).unwrap();
    let failed = |state: Option<&SessionState>| matches!(state, Some(SessionState::Failed(_)));
    let ended = until(&core, &card, failed).await;
    assert_eq!(ended, Some(SessionState::Failed(LaunchProblem::MemoryLost)));
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    stop(&core, &card, true).await;
    until(&core, &card, |state| state.is_none()).await;
}

/// The browser closes and opens again. Nobody has the files open in between.
#[tokio::test(flavor = "multi_thread")]
async fn a_disposable_profile_goes_on_with_its_files() {
    let core = core_with_browser().await;
    let card = disposable(&core, "Shop").await;
    launch(&core, &card).await;
    let first = until(&core, &card, runs).await;
    let cookies = data(&core, &card).join("Cookies");
    std::fs::write(&cookies, "x").unwrap();
    let again = json!({ "profile_ids": [card.id], "route_id": RouteId::DIRECT, "only_now": true });
    ask(&core, "profile_reroute", again).await.unwrap();
    let is_next = |state: Option<&SessionState>| runs(state) && state != first.as_ref();
    until(&core, &card, is_next).await;
    assert!(cookies.exists() && is_off_the_disk(&core, &card).await);
    stop(&core, &card, true).await;
    until(&core, &card, |state| state.is_none()).await;
    assert!(!data(&core, &card).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disposable_profile_outlives_a_crash_with_its_files() {
    let core = core_with_browser().await;
    let card = disposable(&core, "Shop").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    let cookies = data(&core, &card).join("Cookies");
    std::fs::write(&cookies, "x").unwrap();
    let TestCore { dir, core: old, .. } = core;
    let core = core_in(dir, TestHooks::default()).await;
    assert!(runs(state(&core, &card).await.as_ref()));
    assert!(cookies.exists() && is_off_the_disk(&core, &card).await);
    stop(&core, &card, false).await;
    until(&core, &card, |state| state.is_none()).await;
    assert!(!data(&core, &card).exists());
    drop(old);
}

/// Nobody has looked after the browser when its files went, and it has made a folder of its own on the
/// disk since. On Windows with its driver the files are still there in a test.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_that_is_found_without_its_files_is_closed() {
    let core = core_with_browser().await;
    let card = disposable(&core, "Shop").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    let file = core.dir.path().join("run/state.json");
    let mut known: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    known["sessions"][0]["in_memory"] = json!(true);
    std::fs::write(&file, known.to_string()).unwrap();
    let TestCore { dir, core: old, .. } = core;
    let core = core_in(dir, TestHooks::default()).await;
    let failed = |state: Option<&SessionState>| matches!(state, Some(SessionState::Failed(_)));
    let ended = until(&core, &card, failed).await;
    assert_eq!(ended, Some(SessionState::Failed(LaunchProblem::MemoryLost)));
    assert!(!data(&core, &card).exists());
    drop(old);
}

/// The disk with the profiles may not be there for a moment.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_whose_files_were_never_in_memory_stays_open() {
    let core = core_with_browser().await;
    let card = one(&core, "Shop").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    let folder = data(&core, &card).parent().unwrap().to_path_buf();
    std::fs::remove_dir_all(&folder).unwrap();
    let TestCore { dir, core: old, .. } = core;
    let core = core_in(dir, TestHooks::default()).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(runs(state(&core, &card).await.as_ref()));
    stop(&core, &card, true).await;
    until(&core, &card, |state| state.is_none()).await;
    drop(old);
}

/// A program does not end while it waits for a file.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_whose_files_do_not_answer_closes_too() {
    let core = core_with_browser().await;
    if offer(core.dir.path()) != InMemory::Yes {
        return;
    }
    std::fs::write(core.dir.path().join("stuck"), "").unwrap();
    let card = disposable(&core, "Hoards").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    // Whoever asks for the file itself waits as the browser does.
    let begins = data(&core, &card).join("begins");
    while !begins.exists() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    stop(&core, &card, true).await;
    until(&core, &card, |state| state.is_none()).await;
    assert!(!data(&core, &card).exists());
}

async fn disposable(core: &TestCore, name: &str) -> ProfileCard {
    let new = json!({ "name": name, "engine": "aliasmode", "kind": "disposable" });
    create(core, new).await.remove(0)
}

/// What is only in memory would be gone with the next start of the computer.
#[tokio::test(flavor = "multi_thread")]
async fn an_open_disposable_profile_is_not_made_persistent() {
    let core = core_with_browser().await;
    let card = disposable(&core, "Shop").await;
    let update = async |patch: Value| {
        let update = json!({ "profile_id": card.id, "patch": patch });
        ask(&core, "profile_update", update).await
    };
    let persistent = || json!({ "kind": "persistent", "name": "Kept" });
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    let refused = update(persistent()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProfileRunning);
    // Whoever tells all of the card changes nothing by that.
    let same = json!({ "kind": "disposable", "name": "Bank" });
    assert_eq!(update(same).await.unwrap()["name"], "Bank");

    stop(&core, &card, false).await;
    until(&core, &card, |state| state.is_none()).await;
    assert_eq!(update(persistent()).await.unwrap()["kind"], "persistent");
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    std::fs::write(data(&core, &card).join("Cookies"), b"x").unwrap();
    stop(&core, &card, false).await;
    until(&core, &card, |state| state.is_none()).await;
    assert!(data(&core, &card).join("Cookies").exists());
}

async fn fingerprint(core: &TestCore, card: &ProfileCard) -> Value {
    let shown = ask(core, "fingerprint_get", json!({ "profile_id": card.id }));
    shown.await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_learns_later_what_a_disposable_profile_has_passed_for() {
    let core = core_with_browser().await;
    let card = disposable(&core, "Shop").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    let seen = fingerprint(&core, &card).await["identity"]["seed"].take();
    let args = std::fs::read_to_string(data(&core, &card).join("args.txt")).unwrap();
    assert!(args.contains(seen.as_str().unwrap()), "{args}");
    // What the browser throws down lies where it is erased with the rest.
    assert!(data(&core, &card).with_file_name("tmp").is_dir());
    stop(&core, &card, false).await;
    until(&core, &card, |state| state.is_none()).await;
    let left = fingerprint(&core, &card).await;
    assert_ne!(left["identity"]["seed"], seen);
    assert_eq!(left["history"], json!([]));
}

/// Neither the program nor the computer has ended as it should.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_left_of_disposable_profiles_is_erased_at_the_start() {
    let core = core_with_browser().await;
    let left = disposable(&core, "Left").await;
    let in_bin = disposable(&core, "Bin").await;
    let taken = disposable(&core, "Taken").await;
    let kept = one(&core, "Kept").await;
    let binned = json!({ "profile_ids": [in_bin.id] });
    ask(&core, "profile_trash", binned).await.unwrap();
    for card in [&left, &in_bin, &taken, &kept] {
        std::fs::create_dir_all(data(&core, card)).unwrap();
        std::fs::write(data(&core, card).join("Cookies"), b"x").unwrap();
    }
    let before = fingerprint(&core, &left).await["identity"]["seed"].take();
    // Nobody remembers this browser.
    let mut arguments = std::ffi::OsString::from("--user-data-dir=");
    arguments.push(data(&core, &taken));
    let somebody = SpawnSpec {
        program: program(&core),
        args: vec![arguments],
        env: environment_without(|_| false),
    };
    let somebody = spawn(somebody, false).await.unwrap();
    while !data(&core, &taken).join("args.txt").exists() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let TestCore { dir, core: old, .. } = core;
    drop(old);
    let core = core_in(dir, TestHooks::default()).await;
    let is_left = |card| data(&core, card).join("Cookies").exists();
    for _ in 0..500 {
        if !is_left(&left) && !is_left(&in_bin) && sessions(&core).await.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        [&left, &in_bin, &taken, &kept].map(is_left),
        [false, false, true, true]
    );
    assert_ne!(fingerprint(&core, &left).await["identity"]["seed"], before);
    somebody.job.terminate().unwrap();
    somebody.process.exited().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn quitting_closes_the_browsers() {
    let core = core_with_browser().await;
    let card = one(&core, "Shop").await;
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    // One that ends badly on its own must not hold the program.
    let crashes = one(&core, "Crashes").await;
    launch(&core, &crashes).await;
    let failed = |state: Option<&SessionState>| matches!(state, Some(SessionState::Failed(_)));
    until(&core, &crashes, failed).await;
    let late = one(&core, "Crashes").await;
    launch(&core, &late).await;
    until(&core, &late, runs).await;
    let started = std::time::Instant::now();
    ask(&core, "app_quit", json!({})).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    let open = sessions(&core).await;
    assert!(
        open.iter().all(|session| !session.state.is_active()),
        "{open:?}"
    );
    assert!(is_free(&data(&core, &card)));
}

/// The window is still there while a browser takes its time to close.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_ends_opens_nothing_more() {
    let core = core_with_browser().await;
    let slow = one(&core, "Stubborn").await;
    let other = one(&core, "Shop").await;
    launch(&core, &slow).await;
    until(&core, &slow, runs).await;
    let quits = ask(&core, "app_quit", json!({}));
    let opens = async {
        until(&core, &slow, |state| {
            matches!(state, Some(SessionState::Closing { .. }))
        })
        .await;
        let launch = json!({ "profile_ids": [other.id] });
        let cookies = json!({ "profile_id": other.id });
        let another_way = json!({ "profile_ids": [slow.id], "route_id": RouteId::DIRECT });
        [
            ask(&core, "profile_launch", launch).await,
            ask(&core, "cookie_list", cookies).await,
            ask(&core, "profile_reroute", another_way).await,
        ]
    };
    let (quits, opens) = tokio::join!(quits, opens);
    quits.unwrap();
    for opens in opens {
        assert_eq!(opens.unwrap_err().code, ErrorCode::Busy);
    }
    assert!(!data(&core, &other).join("args.txt").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_leaves_its_browsers_opens_no_more_of_them() {
    let core = core_with_browser().await;
    let keep = json!({ "file": { "app": { "keep_browsers_on_exit": true } } });
    ask(&core, "settings_general_set", keep).await.unwrap();
    let new = json!({ "name": "Slow", "count": 6, "engine": "aliasmode" });
    let cards = create(&core, new).await;
    let ids: Vec<_> = cards.iter().map(|card| card.id).collect();
    let launch = json!({ "profile_ids": ids, "allow_direct": true });
    ask(&core, "profile_launch", launch).await.unwrap();
    let begun = || {
        let begun = cards.iter();
        let begun = begun.filter(|card| data(&core, card).join("args.txt").exists());
        begun.count()
    };
    while written_down(&core).len() < 4 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    ask(&core, "app_quit", json!({})).await.unwrap();
    for card in &cards {
        // Those that have begun have their windows after a while.
        until(&core, card, |state| {
            state.is_none_or(|state| runs(Some(state)))
        })
        .await;
    }
    assert_eq!(begun(), 4);
    let left = written_down(&core);
    assert_eq!(left.len(), 4);
    for browser in left {
        let pid = browser["process"]["pid"].as_u64().unwrap();
        Process::open(pid.try_into().unwrap())
            .unwrap()
            .terminate()
            .unwrap();
    }
}

/// On a Mac a browser runs from a copy that has the name and the icon of its profile.
#[cfg(target_os = "macos")]
mod in_the_dock {
    use std::cell::Cell;

    use common::core_with_icons;
    use hp_core::{OPEN, is_browser_copy};
    use hp_domain::ProfileId;

    use super::*;

    const BROWSER: &str = env!("CARGO_BIN_EXE_fake-browser");

    async fn core_with_bundle(browser: &Path) -> TestCore {
        let core = core_with_icons(|_| Some(b"an icon".to_vec())).await;
        let engines = core.dir.path().join(hp_engines::ENGINES);
        let engine = EngineId::ALIASMODE;
        Packages::pretend_installed_in_bundle(&engines, &engine, "159.0", browser).unwrap();
        core
    }

    /// What the only open profile runs from.
    async fn opened(core: &TestCore, card: &ProfileCard) -> PathBuf {
        launch(core, card).await;
        until(core, card, runs).await;
        let program = written_down(core)[0]["process"]["program"].take();
        serde_json::from_value(program).unwrap()
    }

    async fn close(core: &TestCore, card: &ProfileCard) {
        stop(core, card, false).await;
        until(core, card, |state| state.is_none()).await;
    }

    /// Waits until so many copies are left.
    async fn until_copies(core: &TestCore, wanted: usize) {
        let folder = core.dir.path().join(OPEN);
        let count = || {
            let entries = std::fs::read_dir(&folder).unwrap().flatten();
            let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
            names.filter(|name| is_browser_copy(name)).count()
        };
        for _ in 0..500 {
            if count() == wanted {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{} copies", count());
    }

    /// A browser that writes down what it is started from, and does something else in a copy first.
    struct Told {
        work: tempfile::TempDir,
        heard: Cell<usize>,
    }

    impl Told {
        async fn core(in_copy: &str) -> (Self, TestCore) {
            let work = tempfile::tempdir().unwrap();
            let (browser, starts) = (work.path().join("browser"), work.path().join("starts"));
            let script = format!(
                "#!/bin/sh\ncase \"$0\" in\n*/{OPEN}/*) echo copy >> '{0}'; {in_copy};;\n\
                 *) echo installed >> '{0}';;\nesac\nexec '{BROWSER}' \"$@\"\n",
                starts.display()
            );
            std::fs::write(&browser, script).unwrap();
            hp_platform::files::make_executable(&browser).unwrap();
            let core = core_with_bundle(&browser).await;
            let heard = Cell::default();
            (Self { work, heard }, core)
        }

        /// Since the last time somebody asked.
        fn starts(&self) -> Vec<String> {
            let file = self.work.path().join("starts");
            let starts = std::fs::read_to_string(file).unwrap_or_default();
            let starts = starts.lines().map(str::to_owned);
            let new: Vec<_> = starts.skip(self.heard.get()).collect();
            self.heard.update(|heard| heard + new.len());
            new
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_profile_runs_under_its_own_name_and_leaves_no_copy() {
        let core = core_with_bundle(Path::new(BROWSER)).await;
        let card = one(&core, "Shop/12").await;
        let copy = core.dir.path().join(OPEN).join(card.id.to_string());
        for _ in 0..2 {
            let program = opened(&core, &card).await;
            let own = format!("{OPEN}/{}/Shop:12.app/Contents/MacOS/browser", card.id);
            assert!(program.ends_with(own), "{}", program.display());
            let icon = program.parent().unwrap();
            let icon = icon.with_file_name("Resources").join("app.icns");
            assert_eq!(std::fs::read(icon).unwrap(), b"an icon");
            close(&core, &card).await;
            assert!(!copy.exists());
        }
        until_copies(&core, 0).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_private_profile_runs_from_the_installed_browser() {
        let core = core_with_bundle(Path::new(BROWSER)).await;
        let sealed = one(&core, "Sealed").await;
        let seal =
            json!({ "profile_ids": [sealed.id], "password": "seven quiet lamps under water" });
        ask(&core, "profile_seal", seal).await.unwrap();
        until(&core, &sealed, |state| state.is_none()).await;
        let once = json!({ "name": "Once", "engine": "aliasmode", "kind": "disposable" });
        let once = create(&core, once).await.remove(0);
        for card in [&sealed, &once] {
            let program = opened(&core, card).await;
            let installed = "aliasmode/159.0/Browser.app/Contents/MacOS/browser";
            assert!(program.ends_with(installed), "{}", program.display());
            close(&core, card).await;
        }
        assert!(!core.dir.path().join(OPEN).exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_profile_does_not_wait_for_a_program_that_still_runs_from_its_copy() {
        let core = core_with_bundle(Path::new(BROWSER)).await;
        let card = one(&core, "Shop").await;
        let program = opened(&core, &card).await;
        // It writes a file and ends a moment later.
        let helper = SpawnSpec {
            program,
            args: vec!["helper".into(), core.dir.path().into()],
            env: environment_without(|_| false),
        };
        let helper = spawn(helper, true).await.unwrap();
        close(&core, &card).await;
        opened(&core, &card).await;
        until_copies(&core, 1).await;
        helper.process.exited().await.unwrap();
        assert!(core.dir.path().join("late.txt").exists());
        close(&core, &card).await;
        until_copies(&core, 0).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_copy_that_falls_over_gives_way_to_the_installed_browser() {
        let (told, core) = Told::core("exit 3").await;
        let [shop, mail, talk] = ["Shop", "Mail", "Talk"].map(|name| one(&core, name));
        let (shop, mail, talk) = (shop.await, mail.await, talk.await);
        // A second profile without luck proves that it is not the profile.
        for (card, starts) in [
            (&shop, &["copy", "installed"][..]),
            (&shop, &["installed"]),
            (&mail, &["copy", "installed"]),
            (&talk, &["installed"]),
        ] {
            opened(&core, card).await;
            assert_eq!(told.starts(), starts, "{}", card.name);
            close(&core, card).await;
            until_copies(&core, 0).await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_that_fails_for_another_reason_is_not_repeated() {
        let (told, core) = Told::core(":").await;
        let gone = one(&core, "Vanishes").await;
        assert_eq!(failure(&core, &gone).await, LaunchProblem::NoWindow);
        assert_eq!(told.starts(), ["copy"]);
        let refused = one(&core, "Refuses").await;
        let problem = failure(&core, &refused).await;
        assert!(matches!(problem, LaunchProblem::Refused { .. }));
        assert_eq!(told.starts(), ["copy"]);
        // Nobody has lost trust in the copies.
        opened(&core, &one(&core, "Shop").await).await;
        assert_eq!(told.starts(), ["copy"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_profile_closed_at_its_second_start_does_not_spoil_that_of_another() {
        let (told, core) = Told::core("exit 3").await;
        let (slow, mail) = (one(&core, "Slow").await, one(&core, "Mail").await);
        let both = json!({ "profile_ids": [slow.id, mail.id], "allow_direct": true });
        ask(&core, "profile_launch", both).await.unwrap();
        let mut starts = Vec::new();
        while starts.len() < 3 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            starts.extend(told.starts());
        }
        close(&core, &slow).await;
        until(&core, &mail, runs).await;
        starts.extend(told.starts());
        let from_copies = starts.iter().filter(|start| *start == "copy");
        assert_eq!(from_copies.count(), 2);
        // Only one of them has shown that it is the copy.
        opened(&core, &one(&core, "Talk").await).await;
        assert_eq!(told.starts(), ["copy", "installed"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_crash_leaves_only_the_copies_that_still_run() {
        let core = core_with_bundle(Path::new(BROWSER)).await;
        let card = one(&core, "Shop").await;
        let program = opened(&core, &card).await;
        let open = core.dir.path().join(OPEN);
        let left = open.join(ProfileId::new().to_string());
        let others = [open.join(".DS_Store"), open.join("notes")];
        for folder in [&left, &others[1]] {
            std::fs::create_dir(folder).unwrap();
        }
        for file in [&left.join("x"), &others[0]] {
            std::fs::write(file, "").unwrap();
        }
        let TestCore { dir, core: old, .. } = core;
        let core = core_in(dir, TestHooks::default()).await;
        assert!(!left.exists());
        assert!(program.exists());
        until_copies(&core, 1).await;
        close(&core, &card).await;
        until_copies(&core, 0).await;
        // The Finder and the person may have put something there.
        assert!(others.iter().all(|other| other.exists()));
        drop(old);
    }
}

/// Whether the made-up browser that worked in this folder has ended.
#[cfg(windows)]
fn is_free(data: &Path) -> bool {
    let mut lock = std::fs::OpenOptions::new();
    lock.write(true).open(data.join("lockfile")).is_ok()
}

#[cfg(target_os = "macos")]
fn is_free(data: &Path) -> bool {
    let owner = std::fs::read_link(data.join("SingletonLock")).unwrap();
    let pid = owner.to_str().unwrap().rsplit('-').next().unwrap();
    Process::open(pid.parse().unwrap()).is_none()
}
