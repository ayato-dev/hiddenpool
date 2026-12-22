//! Profiles that open and close, with a real program in the place of the browser.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{TestCore, core_in, test_core, ui_env};
use hp_core::TestHooks;
use hp_domain::command::{CommandBus as _, Reply};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::profile::{EngineId, ProfileCard};
use hp_domain::session::{LaunchProblem, Session, SessionState};
use hp_engines::Packages;
use serde_json::{Value, json};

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
    let core = test_core().await;
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join("engines");
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    core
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
    let params = json!({ "profile_ids": [card.id] });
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
    assert!(
        args.contains("--fingerprint-timezone=Europe/Berlin"),
        "{args}"
    );
    // Asking for an open one again changes nothing.
    launch(&core, &card).await;
    assert_eq!(sessions(&core).await.len(), 1);
    let found = ask(&core, "profile_list", json!({ "query": "state:running" })).await;
    assert_eq!(found.unwrap()["items"].as_array().unwrap().len(), 1);

    for name in ["profile_trash", "fingerprint_regenerate"] {
        let refused = ask(&core, name, json!({ "profile_ids": [card.id] })).await;
        assert_eq!(
            refused.unwrap_err().code,
            ErrorCode::ProfileRunning,
            "{name}"
        );
    }

    stop(&core, &card, false).await;
    until(&core, &card, |state| state.is_none()).await;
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
    let crashed = LaunchProblem::Crashed { code: 0xC000_0005 };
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
    let program = core.dir.path().join("engines/aliasmode/159.0/browser.exe");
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

#[tokio::test(flavor = "multi_thread")]
async fn only_a_few_browsers_start_at_once_and_waiting_can_be_given_up() {
    let core = core_with_browser().await;
    let cards = create(
        &core,
        json!({ "name": "Slow", "count": 6, "engine": "aliasmode" }),
    )
    .await;
    let ids: Vec<_> = cards.iter().map(|card| card.id).collect();
    ask(&core, "profile_launch", json!({ "profile_ids": ids }))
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
    // Its data are taken, whoever asks.
    stop(&core, &card, false).await;
    until(&core, &card, |state| state.is_none()).await;
    drop(old);
    // Nothing is left to be found.
    let core = core_in(core.dir, TestHooks::default()).await;
    assert_eq!(sessions(&core).await, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn data_somebody_else_works_with_are_left_alone() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let core = core_with_browser().await;
    let card = one(&core, "Shop").await;
    let folder = data(&core, &card);
    std::fs::create_dir_all(&folder).unwrap();
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .share_mode(0)
        .open(folder.join("lockfile"))
        .unwrap();
    assert_eq!(failure(&core, &card).await, LaunchProblem::InUse);
    drop(lock);
    launch(&core, &card).await;
    until(&core, &card, runs).await;
    stop(&core, &card, true).await;
    until(&core, &card, |state| state.is_none()).await;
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
        let args = std::fs::read_to_string(data(&core, &card).join("args.txt")).unwrap();
        let seed = args.lines().find(|arg| arg.starts_with("--fingerprint="));
        seeds.push(seed.unwrap().to_owned());
        until(&core, &card, |state| state.is_none()).await;
        // "Erase" means now, not at the next start.
        assert!(!data(&core, &card).exists());
    }
    assert_ne!(seeds[0], seeds[1]);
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
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .open(data(&core, &card).join("lockfile"));
    assert!(lock.is_ok(), "{lock:?}");
}
