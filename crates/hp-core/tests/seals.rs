//! Profiles with a password: their data lie in the open only while a browser needs them, whatever
//! happens in between.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::{TestCore, core_after, test_core, ui_env};
use hp_domain::RouteId;
use hp_domain::command::{Caller, Command, CommandBus as _, Reply};
use hp_domain::error::ErrorCode;
use hp_domain::profile::{EngineId, ProfileCard};
use hp_domain::session::{LaunchProblem, SealProblem, Session, SessionState};
use hp_engines::Packages;
use hp_platform::process::Identity;
#[cfg(windows)]
use hp_platform::process::Process;
use serde_json::{Value, json};
use tokio::runtime::Runtime;

const PASSWORD: &str = "seven quiet lamps under water";
const OTHER: &str = "eleven loud trains above clouds";
/// Work with so many bytes takes long enough to be seen.
const LARGE: usize = 32 << 20;

struct Shop {
    core: TestCore,
    card: ProfileCard,
}

impl Shop {
    /// A profile that has been open once and keeps something since then.
    async fn new() -> Self {
        let core = test_core().await;
        let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
        let engines = core.dir.path().join(hp_engines::ENGINES);
        Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
        let new = json!({ "name": "Shop", "engine": "aliasmode", "note": "secret-note" });
        let card = ask(&core, "profile_create", new).await["profiles"][0].take();
        let card = serde_json::from_value(card).unwrap();
        let shop = Self { core, card };
        shop.open().await;
        shop.keep("Cookies", b"cookies");
        shop.keep("Default/Cache/one", b"cache");
        shop.close().await;
        shop
    }

    async fn sealed() -> Self {
        let shop = Self::new().await;
        shop.ask("profile_seal", json!({ "password": PASSWORD }))
            .await;
        shop.is_closed().await;
        shop
    }

    /// Asks for something with this profile.
    async fn ask(&self, name: &str, mut params: Value) -> Value {
        params["profile_ids"] = json!([self.card.id]);
        ask(&self.core, name, params).await
    }

    async fn refused(&self, name: &str, mut params: Value) -> String {
        params["profile_ids"] = json!([self.card.id]);
        let answer = self.core.dispatch(ui_env(name, params)).await;
        format!("{:?}", answer.unwrap_err())
    }

    async fn unlock(&self, password: &str) -> usize {
        let answer = self
            .ask("profile_unlock", json!({ "password": password }))
            .await;
        answer["profiles"].as_array().unwrap().len()
    }

    async fn state(&self) -> Option<SessionState> {
        let sessions = ask(&self.core, "session_list", json!({})).await;
        let sessions: Vec<Session> = serde_json::from_value(sessions).unwrap();
        let mut own = sessions.into_iter();
        let own = own.find(|session| session.profile_id == self.card.id);
        own.map(|session| session.state)
    }

    async fn until(&self, wanted: impl Fn(Option<&SessionState>) -> bool) -> Option<SessionState> {
        for _ in 0..1000 {
            let state = self.state().await;
            if wanted(state.as_ref()) {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("still {:?}", self.state().await);
    }

    async fn is_closed(&self) {
        self.until(|state| state.is_none()).await;
    }

    async fn launch(&self) {
        self.ask("profile_launch", json!({ "allow_direct": true }))
            .await;
    }

    async fn open(&self) {
        self.launch().await;
        let runs =
            |state: Option<&SessionState>| matches!(state, Some(SessionState::Running { .. }));
        self.until(runs).await;
    }

    async fn close(&self) {
        self.ask("profile_stop", json!({})).await;
        self.is_closed().await;
    }

    async fn failure(&self) -> LaunchProblem {
        let failed = |state: Option<&SessionState>| matches!(state, Some(SessionState::Failed(_)));
        match self.until(failed).await {
            Some(SessionState::Failed(problem)) => problem,
            other => panic!("{other:?}"),
        }
    }

    async fn quit(&self) {
        let quit = self.core.dispatch(ui_env("app_quit", json!({}))).await;
        let Ok(Reply::Started(quit)) = quit else {
            panic!("{quit:?}")
        };
        let ended = self.core.wait(quit.op_id, Duration::from_secs(40)).await;
        ended.unwrap();
    }

    fn folder(&self) -> PathBuf {
        let profiles = self.core.dir.path().join("profiles");
        profiles.join(self.card.id.to_string())
    }

    fn keep(&self, name: &str, content: &[u8]) {
        let path = self.folder().join("browser").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    fn kept(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.folder().join("browser").join(name)).ok()
    }

    /// The numbers of the archives.
    fn archives(&self) -> Vec<String> {
        let folder = format!("{}.sealed", self.folder().display());
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        entries
            .map(|entry| entry.file_name().into_string().unwrap())
            .collect()
    }

    async fn card(&self) -> ProfileCard {
        let card = json!({ "profile_id": self.card.id });
        serde_json::from_value(ask(&self.core, "profile_get", card).await).unwrap()
    }

    /// The program that shows a document from its browser.
    #[cfg(windows)]
    async fn reader(&self) -> Process {
        loop {
            let pid = self.kept("reader.txt").unwrap_or_default();
            if let Ok(pid) = String::from_utf8(pid).unwrap().parse() {
                return Process::open(pid).unwrap();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The main process of its browser, as the program would find it again.
    fn browser(&self) -> Identity {
        let state = std::fs::read(self.core.dir.path().join("run/state.json")).unwrap();
        let mut state: Value = serde_json::from_slice(&state).unwrap();
        serde_json::from_value(state["sessions"][0]["process"].take()).unwrap()
    }
}

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

/// The program falls over at once, with everything it was doing.
fn crash(program: Runtime, shop: Shop) -> impl Future<Output = Shop> {
    let Shop { core, card } = shop;
    let TestCore {
        dir,
        keychain,
        store,
        core,
    } = core;
    program.shutdown_background();
    drop((core, store));
    async move {
        Shop {
            core: core_after(dir, keychain).await,
            card,
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_with_a_password_lies_open_only_while_it_runs() {
    let shop = Shop::sealed().await;
    assert!(!shop.folder().exists());
    assert_eq!(shop.archives(), ["1.hpa"]);
    let card = shop.card().await;
    assert!(!card.is_locked() && card.seal.unwrap().size > 0);

    shop.open().await;
    assert_eq!(shop.kept("Cookies").unwrap(), b"cookies");
    assert_eq!(
        shop.kept("Default/Cache/one"),
        None,
        "caches are not worth it"
    );
    shop.keep("Cookies", b"new cookies");
    shop.close().await;
    assert!(!shop.folder().exists());
    assert_eq!(shop.archives(), ["2.hpa"]);

    shop.ask("profile_lock", json!({})).await;
    assert!(shop.card().await.is_locked());
    assert!(
        shop.refused("profile_launch", json!({}))
            .await
            .contains("ProfileLocked")
    );
    // Nobody could read what comes of a check either.
    let check = ui_env("fingerprint_check", json!({ "profile_id": shop.card.id }));
    let refused = shop.core.dispatch(check).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProfileLocked);
    assert_eq!(shop.unlock(OTHER).await, 0);
    assert_eq!(shop.unlock(PASSWORD).await, 1);
    assert_eq!(shop.card().await.note.as_str(), "secret-note");
    assert!(shop.card().await.last_stop_at.is_some());
    shop.open().await;
    assert_eq!(shop.kept("Cookies").unwrap(), b"new cookies");
    // Locked while it is open: it goes on, and closes for good.
    shop.ask("profile_lock", json!({})).await;
    assert!(!shop.card().await.is_locked());
    shop.close().await;
    assert!(shop.card().await.is_locked() && !shop.folder().exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_mind_leaves_no_open_data() {
    let shop = Shop::sealed().await;
    for wait in [0, 5, 20, 60] {
        shop.launch().await;
        tokio::time::sleep(Duration::from_millis(wait)).await;
        shop.close().await;
        assert!(!shop.folder().exists(), "after {wait} ms");
        assert_eq!(shop.archives().len(), 1);
    }
    shop.open().await;
    assert_eq!(shop.kept("Cookies").unwrap(), b"cookies");
    shop.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_password_takes_over_at_once() {
    let shop = Shop::sealed().await;
    let wrong = json!({ "old": OTHER, "new": OTHER });
    assert!(
        shop.refused("profile_password", wrong)
            .await
            .contains("password_wrong")
    );
    let right = json!({ "old": PASSWORD, "new": OTHER });
    shop.ask("profile_password", right).await;
    shop.is_closed().await;
    shop.ask("profile_lock", json!({})).await;
    assert_eq!(shop.unlock(PASSWORD).await, 0);
    assert_eq!(shop.unlock(OTHER).await, 1);
    assert_eq!(shop.archives(), ["2.hpa"]);
    shop.open().await;
    assert_eq!(shop.kept("Cookies").unwrap(), b"cookies");
    shop.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_password_the_profile_is_an_ordinary_one() {
    let shop = Shop::sealed().await;
    shop.ask("profile_lock", json!({})).await;
    let wrong = shop
        .refused("profile_unseal", json!({ "password": OTHER }))
        .await;
    assert!(wrong.contains("password_wrong"));
    shop.ask("profile_unseal", json!({ "password": PASSWORD }))
        .await;
    shop.is_closed().await;
    assert_eq!(shop.card().await.seal, None);
    assert_eq!(shop.kept("Cookies").unwrap(), b"cookies");
    assert_eq!(shop.archives().len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn weak_passwords_and_strangers_are_refused() {
    let shop = Shop::new().await;
    for (password, reason) in [
        ("short", "password_short"),
        ("passwordpassword", "password_guessable"),
        ("Shop Shop Shop Shop", "password_guessable"),
    ] {
        for name in ["password_check", "profile_seal"] {
            let answer = shop.refused(name, json!({ "password": password })).await;
            assert!(answer.contains(reason), "{answer}");
        }
    }
    // A good one is not given to anybody yet.
    shop.ask("password_check", json!({ "password": PASSWORD }))
        .await;
    assert_eq!(shop.card().await.seal, None);
    // An agent or a script cannot give a password, whatever it is.
    let params = json!({ "profile_ids": [shop.card.id], "password": PASSWORD });
    for name in [
        "password_check",
        "profile_seal",
        "profile_create_sealed",
        "profile_unlock",
        "profile_password",
        "profile_unseal",
    ] {
        let command = Command::from_json(name, params.clone(), &Caller::Cli);
        assert!(command.is_err(), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_profile_has_its_password_or_is_not_there() {
    let core = test_core().await;
    let new = |password: &str| {
        let create = json!({ "name": "Main wallet of Alice", "engine": "aliasmode", "count": 2 });
        json!({ "create": create, "password": password })
    };
    // Good enough for anybody but them.
    let answer = new("Main wallet of Alice 2026");
    let answer = core.dispatch(ui_env("profile_create_sealed", answer)).await;
    let answer = format!("{:?}", answer.unwrap_err());
    assert!(answer.contains("password_guessable"), "{answer}");
    let profiles = async || {
        let list = ask(&core, "profile_list", json!({})).await["items"].take();
        serde_json::from_value::<Vec<ProfileCard>>(list).unwrap()
    };
    assert_eq!(profiles().await, []);

    let created = ask(&core, "profile_create_sealed", new(PASSWORD)).await;
    assert_eq!(created["profiles"].as_array().unwrap().len(), 2);
    for _ in 0..1000 {
        if profiles().await.iter().all(|card| card.seal.is_some()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{:?}", profiles().await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_archive_opens_nothing_and_is_not_overwritten() {
    let shop = Shop::sealed().await;
    let path = format!("{}.sealed/1.hpa", shop.folder().display());
    let mut archive = std::fs::read(&path).unwrap();
    let middle = archive.len() / 2;
    archive[middle] ^= 1;
    std::fs::write(&path, &archive).unwrap();
    shop.launch().await;
    let problem = LaunchProblem::NotOpened(SealProblem::Damaged);
    assert_eq!(shop.failure().await, problem);
    assert!(!shop.folder().exists());
    assert_eq!(std::fs::read(&path).unwrap(), archive);
    std::fs::remove_file(&path).unwrap();
    shop.launch().await;
    let problem = LaunchProblem::NotOpened(SealProblem::Missing);
    assert_eq!(shop.failure().await, problem);
    // Neither does another password pretend that all is well.
    shop.ask("profile_stop", json!({})).await;
    shop.ask("profile_password", json!({ "old": PASSWORD, "new": OTHER }))
        .await;
    let problem = LaunchProblem::PasswordNotChanged(SealProblem::Missing);
    assert_eq!(shop.failure().await, problem);
}

/// Somebody else has sat down at the computer meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn only_its_own_password_keeps_a_profile_that_is_to_be_locked() {
    let shop = Shop::sealed().await;
    for (password, count) in [(OTHER, 0), (PASSWORD, 1)] {
        shop.open().await;
        shop.ask("profile_lock", json!({})).await;
        assert_eq!(shop.unlock(password).await, count);
        shop.close().await;
        assert_eq!(shop.card().await.is_locked(), count == 0, "{password}");
        shop.unlock(PASSWORD).await;
    }
}

/// The other browsers may stay open after the program: they have nothing to hide.
#[tokio::test(flavor = "multi_thread")]
async fn the_program_does_not_end_before_the_data_are_sealed() {
    let shop = Shop::sealed().await;
    let keep = json!({ "file": { "app": { "keep_browsers_on_exit": true } } });
    ask(&shop.core, "settings_general_set", keep).await;
    shop.open().await;
    shop.keep("Cookies", b"new cookies");
    shop.quit().await;
    assert!(!shop.folder().exists());
    assert_eq!(shop.archives(), ["2.hpa"]);
}

/// Its browser has a window, and nobody hears it: the program does not wait for its words.
#[tokio::test(flavor = "multi_thread")]
async fn a_silent_browser_does_not_leave_the_data_in_the_open() {
    let shop = Shop::sealed().await;
    let deaf = json!({ "profile_id": shop.card.id, "patch": { "name": "Deaf" } });
    ask(&shop.core, "profile_update", deaf).await;
    let launch = json!({ "allow_direct": true, "launch_mode": "managed" });
    shop.ask("profile_launch", launch).await;
    // Those of the browser before it come out of the archive.
    let has_begun = || {
        let args = shop.kept("args.txt").unwrap_or_default();
        String::from_utf8_lossy(&args).contains("Deaf")
    };
    while !has_begun() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    shop.keep("Cookies", b"new cookies");
    shop.quit().await;
    assert!(!shop.folder().exists());
    assert_eq!(shop.archives(), ["2.hpa"]);
}

/// Nobody could know that the proxy was in use. Going online without it would be the worst.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_whose_proxy_is_gone_does_not_open() {
    let shop = Shop::new().await;
    let text = json!({ "text": "socks5://198.51.100.1:1080" });
    ask(&shop.core, "route_import", text).await;
    let routes = ask(&shop.core, "route_list", json!({})).await;
    let routes = routes["items"].as_array().unwrap();
    let route = routes.iter().find(|route| route["kind"] == "proxy");
    let route = route.unwrap()["id"].clone();
    shop.ask("route_distribute", json!({ "route_ids": [route] }))
        .await;
    shop.ask("profile_seal", json!({ "password": PASSWORD }))
        .await;
    shop.is_closed().await;
    // While it is unlocked the proxy is known to be in use.
    let delete = json!({ "route_ids": [route] });
    let in_use = shop
        .core
        .dispatch(ui_env("route_delete", delete.clone()))
        .await;
    assert!(in_use.is_err());
    shop.ask("profile_lock", json!({})).await;
    ask(&shop.core, "route_delete", delete).await;
    shop.unlock(PASSWORD).await;
    shop.launch().await;
    assert_eq!(shop.failure().await, LaunchProblem::NoRoute);
    let note = json!({ "profile_id": shop.card.id, "patch": { "note": "x" } });
    ask(&shop.core, "profile_update", note).await;
    // It would need another proxy without the password too.
    shop.ask("profile_unseal", json!({ "password": PASSWORD }))
        .await;
    assert_eq!(shop.failure().await, LaunchProblem::NoRoute);
    assert!(shop.card().await.seal.is_some() && !shop.folder().exists());
    assert_eq!(shop.archives(), ["1.hpa"]);
}

/// Making a key of the password takes a while, and the person may open the profile meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_hears_that_there_is_a_password_gets_one() {
    let shop = Shop::new().await;
    let ids = json!([shop.card.id]);
    let give = json!({ "profile_ids": ids, "password": PASSWORD });
    let open = json!({ "profile_ids": ids, "allow_direct": true });
    let (given, _) = tokio::join!(
        shop.core.dispatch(ui_env("profile_seal", give)),
        shop.core.dispatch(ui_env("profile_launch", open)),
    );
    if let Err(refused) = &given {
        assert_eq!(refused.code, ErrorCode::ProfileRunning);
    }
    let is_open =
        |state: Option<&SessionState>| matches!(state, None | Some(SessionState::Running { .. }));
    shop.until(is_open).await;
    shop.close().await;
    assert_eq!(shop.card().await.seal.is_some(), given.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_that_is_busy_is_locked_afterwards() {
    let shop = Shop::sealed().await;
    // It does not get as far as its data.
    shop.launch().await;
    shop.ask("profile_lock", json!({})).await;
    shop.close().await;
    assert!(shop.card().await.is_locked());

    // Its archive goes into a file.
    shop.unlock(PASSWORD).await;
    shop.open().await;
    shop.keep("large", &vec![7; LARGE]);
    shop.close().await;
    let file = shop.core.dir.path().join("shop.hiddenpool");
    let export = json!({ "profile_ids": [shop.card.id], "path": file, "password": OTHER });
    let export = shop.core.dispatch(ui_env("profile_export", export)).await;
    let Ok(Reply::Started(export)) = export else {
        panic!("{export:?}")
    };
    shop.until(|state| matches!(state, Some(SessionState::Moving { .. })))
        .await;
    shop.ask("profile_lock", json!({})).await;
    let ended = shop.core.wait(export.op_id, Duration::from_secs(40)).await;
    ended.unwrap();
    for _ in 0..100 {
        if shop.card().await.is_locked() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("it is still unlocked");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_locked_while_it_gets_its_password_is_locked() {
    let shop = Shop::new().await;
    shop.keep("large", &vec![7; LARGE]);
    shop.ask("profile_seal", json!({ "password": PASSWORD }))
        .await;
    shop.ask("profile_lock", json!({})).await;
    shop.is_closed().await;
    assert!(shop.card().await.is_locked());
}

/// It has nothing to encrypt or to erase on the way, whatever kind of profile it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_that_goes_on_another_way_keeps_its_open_data() {
    let mut shop = Shop::sealed().await;
    let clone = json!({ "profile_id": shop.card.id, "name": "Passing", "kind": "disposable" });
    let clone = ask(&shop.core, "profile_clone", clone).await;
    for card in [shop.card.clone(), serde_json::from_value(clone).unwrap()] {
        shop.card = card;
        shop.open().await;
        shop.keep("Cookies", b"new cookies");
        let (browser, archives) = (shop.browser(), shop.archives());
        let direct = json!({ "route_id": RouteId::DIRECT, "only_now": true });
        shop.ask("profile_reroute", direct).await;
        while browser.find().is_some() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        shop.until(|state| {
            assert!(!matches!(state, Some(SessionState::Sealing { .. })));
            matches!(state, Some(SessionState::Running { .. }))
        })
        .await;
        assert_eq!(shop.kept("Cookies").unwrap(), b"new cookies");
        assert_eq!(shop.archives(), archives);
        shop.close().await;
        assert!(!shop.folder().exists());
    }
}

/// It closes to go on another way, and the person has had enough.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_that_is_stopped_does_not_open_again() {
    let shop = Shop::sealed().await;
    shop.open().await;
    let direct = json!({ "route_id": RouteId::DIRECT, "only_now": true });
    shop.ask("profile_reroute", direct).await;
    shop.ask("profile_stop", json!({})).await;
    shop.is_closed().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(shop.state().await, None);
    assert!(!shop.folder().exists());
}

/// The data are encrypted, and beside them they still lie in the open.
#[tokio::test(flavor = "multi_thread")]
async fn open_data_that_do_not_go_away_are_told_and_tried_again() {
    let shop = Shop::sealed().await;
    shop.open().await;
    shop.keep("Cookies", b"new cookies");
    // On its way out the folder goes through this one.
    let way_out = shop.folder().with_file_name(".purge");
    std::fs::remove_dir_all(&way_out).unwrap();
    std::fs::write(&way_out, "").unwrap();
    shop.ask("profile_stop", json!({})).await;
    let problem = LaunchProblem::NotSealed(SealProblem::Disk);
    assert_eq!(shop.failure().await, problem);
    assert!(shop.folder().exists());
    // Whoever closes it once more does not close their eyes to that.
    shop.ask("profile_stop", json!({})).await;
    assert_eq!(shop.state().await, Some(SessionState::Failed(problem)));

    std::fs::remove_file(&way_out).unwrap();
    shop.ask("profile_lock", json!({})).await;
    shop.is_closed().await;
    assert!(!shop.folder().exists() && shop.card().await.is_locked());
    shop.unlock(PASSWORD).await;
    shop.open().await;
    assert_eq!(shop.kept("Cookies").unwrap(), b"new cookies");
    shop.close().await;
}

/// The document lies among the data, so they cannot go before it is closed. Until then the person
/// may write on.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn data_a_document_holds_go_when_it_is_closed() {
    let shop = Shop::sealed().await;
    let reads = json!({ "profile_id": shop.card.id, "patch": { "name": "Reads" } });
    ask(&shop.core, "profile_update", reads).await;
    shop.open().await;
    let reader = shop.reader().await;
    shop.ask("profile_stop", json!({})).await;
    let problem = LaunchProblem::NotSealed(SealProblem::Busy);
    assert_eq!(shop.failure().await, problem);
    let letter = shop.folder().join("downloads/letter.txt");
    std::fs::write(&letter, "Dear Alice, dear Bob").unwrap();
    reader.terminate().unwrap();
    shop.is_closed().await;
    assert!(!shop.folder().exists());
    let quiet = json!({ "profile_id": shop.card.id, "patch": { "name": "Shop" } });
    ask(&shop.core, "profile_update", quiet).await;
    shop.open().await;
    assert_eq!(std::fs::read(letter).unwrap(), b"Dear Alice, dear Bob");
    shop.close().await;
}

/// "Relaunch" in the settings of the browser is not its end.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_that_begins_anew_does_not_cost_the_data() {
    let shop = Shop::sealed().await;
    let relaunches = json!({ "profile_id": shop.card.id, "patch": { "name": "Relaunches" } });
    ask(&shop.core, "profile_update", relaunches).await;
    shop.open().await;
    shop.keep("Cookies", b"new cookies");
    shop.keep("relaunch", b"");
    let is_anew = |_: Option<&SessionState>| shop.kept("anew.txt").is_some();
    shop.until(is_anew).await;
    let runs = |state: Option<&SessionState>| matches!(state, Some(SessionState::Running { .. }));
    shop.until(|state| !runs(state)).await;
    shop.until(runs).await;
    assert_eq!(shop.archives(), ["1.hpa"], "nobody has sealed it meanwhile");
    shop.close().await;
    assert!(!shop.folder().exists());
    shop.open().await;
    assert_eq!(shop.kept("Cookies").unwrap(), b"new cookies");
    shop.close().await;
}

/// Whoever deletes the open data does not delete the archive with them.
#[tokio::test(flavor = "multi_thread")]
async fn an_empty_archive_never_takes_the_place_of_the_data() {
    let shop = Shop::sealed().await;
    let other = json!({ "old": PASSWORD, "new": PASSWORD });
    for (name, params) in [("profile_lock", json!({})), ("profile_password", other)] {
        // The database says that the data lie open, and there are none.
        let seals = shop.core.store.seals();
        seals.opens(shop.card.id, None).await.unwrap();
        shop.ask(name, params).await;
        shop.is_closed().await;
        shop.unlock(PASSWORD).await;
        shop.open().await;
        assert_eq!(shop.kept("Cookies").unwrap(), b"cookies", "{name}");
        shop.close().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_left_of_a_deleted_profile() {
    let shop = Shop::sealed().await;
    shop.ask("profile_lock", json!({})).await;
    shop.ask("profile_trash", json!({})).await;
    assert_eq!(shop.archives().len(), 1);
    shop.ask("profile_purge", json!({})).await;
    assert_eq!(shop.archives().len(), 0);
}

#[test]
fn what_a_crash_has_left_open_is_sealed_at_the_next_start() {
    let program = Runtime::new().unwrap();
    let shop = program.block_on(async {
        let shop = Shop::sealed().await;
        shop.open().await;
        shop.keep("Cookies", b"new cookies");
        shop
    });
    let browser = shop.browser();
    let next = crash(program, shop);
    // The browser goes down as well, as when the power fails.
    browser.find().unwrap().terminate().unwrap();
    Runtime::new().unwrap().block_on(async {
        let shop = next.await;
        for _ in 0..500 {
            if !shop.folder().exists() && shop.state().await.is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!shop.folder().exists(), "{:?}", shop.state().await);
        let mut archives = shop.archives();
        archives.sort();
        assert_eq!(archives, ["1.hpa", "2.hpa"], "it may be needed yet");
        assert!(
            shop.card().await.is_locked(),
            "nobody has given the password yet"
        );
        assert_eq!(shop.unlock(PASSWORD).await, 1);
        shop.open().await;
        assert_eq!(shop.kept("Cookies").unwrap(), b"new cookies");
        shop.close().await;
        assert_eq!(shop.archives(), ["3.hpa"]);
    });
}

#[test]
fn a_browser_that_outlives_the_program_is_sealed_when_it_closes() {
    let program = Runtime::new().unwrap();
    let shop = program.block_on(async {
        let shop = Shop::sealed().await;
        shop.open().await;
        shop
    });
    let next = crash(program, shop);
    Runtime::new().unwrap().block_on(async {
        let shop = next.await;
        shop.keep("Cookies", b"new cookies");
        shop.close().await;
        assert!(!shop.folder().exists());
        assert!(shop.card().await.is_locked());
        shop.unlock(PASSWORD).await;
        shop.open().await;
        assert_eq!(shop.kept("Cookies").unwrap(), b"new cookies");
        shop.close().await;
    });
}

#[test]
fn without_the_key_of_the_computer_open_data_wait_for_the_password() {
    let program = Runtime::new().unwrap();
    let mut shop = program.block_on(async {
        let shop = Shop::sealed().await;
        shop.open().await;
        shop.keep("Cookies", b"new cookies");
        shop
    });
    // Another Windows: its keychain knows nothing.
    shop.core.keychain = Arc::default();
    let browser = shop.browser();
    let next = crash(program, shop);
    browser.find().unwrap().terminate().unwrap();
    Runtime::new().unwrap().block_on(async {
        let shop = next.await;
        assert!(shop.card().await.is_locked());
        let waits = LaunchProblem::NotSealed(SealProblem::Locked);
        assert_eq!(shop.failure().await, waits);
        assert_eq!(
            shop.kept("Cookies").unwrap(),
            b"new cookies",
            "nothing is lost"
        );
        assert_eq!(shop.unlock(OTHER).await, 0);
        assert!(shop.folder().exists());
        // Whoever gives the password finds everything in order.
        shop.unlock(PASSWORD).await;
        assert!(!shop.folder().exists() && shop.state().await.is_none());
        shop.ask("profile_lock", json!({})).await;
        shop.is_closed().await;
        assert!(!shop.folder().exists() && shop.card().await.is_locked());
        shop.unlock(PASSWORD).await;
        shop.open().await;
        assert_eq!(shop.kept("Cookies").unwrap(), b"new cookies");
        shop.close().await;
    });
}
