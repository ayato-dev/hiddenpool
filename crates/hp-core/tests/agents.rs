//! Agents come in over the protocol, work with profiles and wait for the word of the person.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::Path;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};

use common::{TestCore, build_core, ui_env};
use hp_core::TestHooks;
use hp_domain::RouteId;
use hp_domain::agent::{Area, Rights, Rule};
use hp_domain::command::{CommandBus as _, CommandName, OperationOutcome, Reply};
use hp_domain::profile::EngineId;
use hp_engines::Packages;
use rmcp::model::{CallToolRequest, CallToolRequestParams, ClientRequest};
use rmcp::service::{PeerRequestOptions, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{RoleClient, ServiceExt as _};
use serde_json::{Value, json};
use tokio::net::TcpListener;

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

/// Waits until it is so.
async fn until(
    core: &TestCore,
    name: &str,
    params: Value,
    is_so: impl Fn(&Value) -> bool,
) -> Value {
    let since = Instant::now();
    loop {
        let told = ask(core, name, params.clone()).await;
        if is_so(&told) {
            return told;
        }
        assert!(since.elapsed() < Duration::from_secs(20), "{name}: {told}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A core with a browser and a free port for agents.
async fn core() -> TestCore {
    core_with(TestHooks::default()).await
}

async fn core_with(hooks: TestHooks) -> TestCore {
    let core = build_core(hooks).await;
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join(hp_engines::ENGINES);
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    let port = json!({ "db": { "mcp.port": free_port().await } });
    ask(&core, "settings_general_set", port).await;
    core
}

/// The door opens a little later, so no other test may get the same one meanwhile. Systems give
/// connections theirs from 32768 on.
async fn free_port() -> u16 {
    static NEXT: LazyLock<AtomicU16> = LazyLock::new(|| {
        let ours = u16::try_from(std::process::id() % 10_000).unwrap();
        AtomicU16::new(20_000 + ours)
    });
    loop {
        let port = NEXT.fetch_add(1, Ordering::Relaxed);
        if TcpListener::bind(("127.0.0.1", port)).await.is_ok() {
            return port;
        }
    }
}

struct Agent {
    client: RunningService<RoleClient, ()>,
    id: Value,
}

async fn come_in(core: &TestCore, key: &str) -> Option<RunningService<RoleClient, ()>> {
    let port = ask(core, "agent_list", json!({})).await["port"].take();
    let address = format!("http://127.0.0.1:{port}/mcp");
    let config = StreamableHttpClientTransportConfig::with_uri(address).auth_header(key);
    ().serve(StreamableHttpClientTransport::from_config(config))
        .await
        .ok()
}

/// `look`: it may only see. `work`: as an agent that has just been let in.
fn rights(level: &str) -> Rights {
    let look = Rights::all(Rule::Deny).with(Area::See, Rule::Allow);
    let look = look.with(Area::ReadPages, Rule::Allow);
    match level {
        "look" => look,
        "work" => Rights::default(),
        "all" => Rights::all(Rule::Allow),
        other => panic!("{other}"),
    }
}

async fn agent(core: &TestCore, name: &str, level: &str) -> Agent {
    let made = ask(
        core,
        "agent_create",
        json!({ "name": name, "rights": rights(level) }),
    )
    .await;
    // The first one opens the door.
    until(core, "agent_list", json!({}), |list| {
        list["door"]["state"] == "open"
    })
    .await;
    let client = come_in(core, made["key"].as_str().unwrap()).await.unwrap();
    Agent {
        client,
        id: made["agent"]["id"].clone(),
    }
}

impl Agent {
    /// `Err` with the code when it is refused.
    async fn call(&self, name: &str, params: Value) -> Result<String, String> {
        let params = params.as_object().unwrap().clone();
        let request = CallToolRequestParams::new(name.to_owned()).with_arguments(params);
        let result = self.client.call_tool(request).await.unwrap();
        let told = serde_json::to_value(&result.content[0]).unwrap();
        let text = told["text"].as_str().unwrap().to_owned();
        if result.is_error == Some(true) {
            return Err(text);
        }
        Ok(text)
    }

    async fn json(&self, name: &str, params: Value) -> Value {
        serde_json::from_str(&self.call(name, params).await.unwrap()).unwrap()
    }
}

fn code(told: &Result<String, String>) -> &str {
    let refused = told.as_ref().unwrap_err();
    refused.split(':').next().unwrap()
}

/// The person answers the first question there is, and tells what it was.
async fn answers(core: &TestCore, is_allowed: bool, remember: &str) -> Value {
    let asks = |list: &Value| !list["asks"].as_array().unwrap().is_empty();
    let list = until(core, "agent_list", json!({}), asks).await;
    let asked = &list["asks"][0];
    let word = json!({ "ask_id": asked["id"], "is_allowed": is_allowed, "remember": remember });
    ask(core, "agent_answer", word).await;
    asked.clone()
}

/// The readiness of the stage: an agent creates a profile, opens it and works with a page.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_creates_a_profile_opens_it_and_works_with_a_page() {
    let core = core().await;
    assert_eq!(
        ask(&core, "agent_list", json!({})).await["door"]["state"],
        "closed"
    );
    let claude = agent(&core, "Claude", "all").await;
    let new = json!({ "name": "Shop", "engine": "aliasmode", "route_ids": [RouteId::DIRECT] });
    let made = claude.json("profile_create", new).await;
    let id = made["profiles"][0]["id"].clone();
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "wait_s": 30 });
    let opened = claude.json("profile_launch", launch).await;
    assert_eq!(opened[0]["state"], "running", "{opened}");
    let page = json!({ "profile_id": id, "url": "https://shop.example/cart?user=ada" });
    claude.call("page_navigate", page).await.unwrap();
    let snapshot = claude
        .call("page_snapshot", json!({ "profile_id": id }))
        .await
        .unwrap();
    assert!(snapshot.contains("- button \"Go\" e1\n"), "{snapshot}");
    let typed = json!({ "profile_id": id, "ref": "e2", "text": "Ada Lovelace" });
    claude.call("page_type", typed).await.unwrap();
    let text = claude
        .call("page_text", json!({ "profile_id": id }))
        .await
        .unwrap();
    assert!(
        text.contains("<page_content>") && text.contains("Ada Lovelace"),
        "{text}"
    );

    // The person sees all of it, but neither the words nor the way inside the site.
    let is_whole = |journal: &Value| journal.as_array().unwrap().len() == 6;
    let journal = until(&core, "agent_journal", json!({ "limit": 50 }), is_whole).await;
    let typed = &journal[1];
    assert_eq!(
        (typed["command"].as_str(), typed["agent"].as_str()),
        (Some("page_type"), Some("Claude"))
    );
    assert_eq!(
        (&typed["site"], &typed["profile_ids"]),
        (&json!("https://shop.example"), &json!([id]))
    );
    assert!(typed.get("error").is_none());
    let all = journal.to_string();
    assert!(!all.contains("Lovelace") && !all.contains("cart"), "{all}");
    let sessions = ask(&core, "session_list", json!({})).await;
    assert_eq!(
        sessions[0]["hold"],
        json!({ "who": "agent", "name": "Claude" })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_dangerous_waits_for_the_word_of_the_person() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let new =
        |name: &str| json!({ "name": name, "engine": "aliasmode", "route_ids": [RouteId::DIRECT] });
    let mut ids = Vec::new();
    for name in ["A", "B", "C"] {
        let made = claude.json("profile_create", new(name)).await;
        ids.push(made["profiles"][0]["id"].clone());
    }
    let trash = |id: &Value| json!({ "profile_ids": [id] });
    let answers = |is_allowed, remember| answers(&core, is_allowed, remember);
    let (told, ask_of) = tokio::join!(
        claude.call("profile_trash", trash(&ids[0])),
        answers(false, "everywhere")
    );
    assert_eq!(code(&told), "CONSENT_REFUSED");
    assert_eq!(
        (&ask_of["command"], &ask_of["profile_ids"]),
        (&json!("profile_trash"), &json!([ids[0]]))
    );
    assert_eq!(
        (&ask_of["agent"], &ask_of["can_remember"]),
        (&json!("Claude"), &json!(true))
    );

    let (told, _) = tokio::join!(
        claude.call("profile_trash", trash(&ids[0])),
        answers(true, "no")
    );
    assert_eq!(told.unwrap(), "{\"count\":1}");
    // For always: with this profile, then with all of them.
    let (told, _) = tokio::join!(
        claude.call("profile_trash", trash(&ids[1])),
        answers(true, "profiles")
    );
    told.unwrap();
    claude
        .call("profile_restore", trash(&ids[1]))
        .await
        .unwrap();
    claude.call("profile_trash", trash(&ids[1])).await.unwrap();
    let (told, _) = tokio::join!(
        claude.call("profile_trash", trash(&ids[2])),
        answers(true, "everywhere")
    );
    told.unwrap();
    // What cannot be undone is asked about every time, whatever has been said.
    let (told, ask_of) = tokio::join!(
        claude.call("trash_empty", json!({})),
        answers(true, "everywhere")
    );
    told.unwrap();
    assert_eq!(ask_of["can_remember"], false);
    let (told, _) = tokio::join!(claude.call("trash_empty", json!({})), answers(false, "no"));
    assert_eq!(code(&told), "CONSENT_REFUSED");
    let list = ask(&core, "agent_list", json!({})).await;
    let allowed = list["agents"][0]["allowed"].as_array().unwrap();
    assert!(
        allowed
            .iter()
            .all(|allowed| allowed["command"] == "profile_trash"),
        "{allowed:?}"
    );
}

/// Whatever is put into the bin after the question is not among what the person has said yes to.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_to_emptying_the_bin_is_for_what_lies_there_now() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let trash = async |id: &Value| {
        ask(&core, "profile_trash", json!({ "profile_ids": [id] })).await;
    };
    let (old, later) = (profile(&core).await, profile(&core).await);
    trash(&old).await;
    let says_yes = async {
        let asks = |list: &Value| !list["asks"].as_array().unwrap().is_empty();
        until(&core, "agent_list", json!({}), asks).await;
        trash(&later).await;
        answers(&core, true, "no").await
    };
    let (told, asked) = tokio::join!(claude.call("trash_empty", json!({})), says_yes);
    assert_eq!(told.unwrap(), "{\"count\":1,\"kept\":0}");
    assert_eq!(asked["profile_ids"], json!([old]));
    let left = ask(&core, "profile_list", json!({ "in_trash": true })).await;
    assert_eq!(left["items"].as_array().unwrap().len(), 1, "{left}");
    // The same call is another question now.
    let (told, asked) = tokio::join!(
        claude.call("trash_empty", json!({})),
        answers(&core, false, "no")
    );
    assert_eq!(code(&told), "CONSENT_REFUSED");
    assert_eq!(asked["profile_ids"], json!([later]));
}

/// Whatever the person has not saved in a browser of theirs is not for an agent to lose.
#[tokio::test(flavor = "multi_thread")]
async fn the_browser_of_the_person_is_closed_only_with_their_word() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let new = json!({ "name": "Mine", "engine": "aliasmode", "route_ids": [RouteId::DIRECT] });
    let id = ask(&core, "profile_create", new).await["profiles"][0]["id"].take();
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "wait_s": 30 });
    ask(&core, "profile_launch", launch).await;
    // A yes for always to closing what the agent itself has opened does not cover it.
    let update = json!({ "agent_id": claude.id, "rights": Rights::all(Rule::Ask) });
    ask(&core, "agent_update", update).await;
    let stop = |id: &Value| json!({ "profile_ids": [id] });
    let nobody = json!(hp_domain::ProfileId::new());
    let (told, _) = tokio::join!(
        claude.call("profile_stop", stop(&nobody)),
        answers(&core, true, "everywhere")
    );
    told.unwrap();
    claude.call("profile_stop", stop(&nobody)).await.unwrap();
    let (told, asked) = tokio::join!(
        claude.call("profile_stop", stop(&id)),
        answers(&core, false, "no")
    );
    assert_eq!(code(&told), "CONSENT_REFUSED");
    assert_eq!(asked["command"], "profile_stop_delete");
    let sessions = ask(&core, "session_list", json!({})).await;
    assert_eq!(sessions[0]["state"], "running");
}

/// It waits for their answer to a question of a page.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_of_the_person_that_does_not_close_yet_is_still_theirs() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let new = json!({ "name": "Stubborn", "engine": "aliasmode", "route_ids": [RouteId::DIRECT] });
    let id = ask(&core, "profile_create", new).await["profiles"][0]["id"].take();
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "wait_s": 30 });
    ask(&core, "profile_launch", launch).await;
    ask(&core, "profile_stop", json!({ "profile_ids": [id] })).await;
    until(&core, "session_list", json!({}), |list| {
        list[0]["state"] == "closing"
    })
    .await;
    let force = json!({ "profile_ids": [id], "force": true });
    let (told, asked) = tokio::join!(
        claude.call("profile_stop", force.clone()),
        answers(&core, false, "no")
    );
    assert_eq!(code(&told), "CONSENT_REFUSED");
    assert_eq!(asked["command"], "profile_stop_delete");
    assert_eq!(state(&core).await["state"], "closing");
    ask(&core, "profile_stop", force).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_the_person_makes_of_a_profile_is_broken_off_only_with_their_word() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let id = profile(&core).await;
    let folder = core.dir.path().join("profiles").join(id.as_str().unwrap());
    std::fs::create_dir_all(folder.join("browser/Default")).unwrap();
    std::fs::write(folder.join("browser/Default/large"), vec![7; 48 << 20]).unwrap();
    let file = core.dir.path().join("mine.hiddenpool");
    let export = json!({ "profile_ids": [id], "path": file, "password": "seven quiet lamps" });
    let export = core.dispatch(ui_env("profile_export", export)).await;
    let Ok(Reply::Started(export)) = export else {
        panic!("{export:?}")
    };
    let is_moving = |list: &Value| list[0]["state"] == "moving";
    until(&core, "session_list", json!({}), is_moving).await;
    let (told, asked) = tokio::join!(
        claude.call("profile_stop", json!({ "profile_ids": [id] })),
        answers(&core, false, "no")
    );
    assert_eq!(code(&told), "CONSENT_REFUSED");
    assert_eq!(asked["command"], "profile_stop_delete");
    let ended = core.wait(export.op_id, Duration::from_secs(60)).await;
    assert!(
        matches!(ended, Ok(OperationOutcome::Succeeded(_))),
        "{ended:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_extension_of_the_person_leaves_their_browser_only_with_their_word() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let id = profile(&core).await;
    for (more, wanted) in [
        (json!({}), "profile_launch_delete"),
        (
            json!({ "allow_direct": true }),
            "profile_launch_direct_delete",
        ),
    ] {
        let mut launch = json!({ "profile_ids": [id], "remove_foreign": true });
        let all = launch.as_object_mut().unwrap();
        all.extend(more.as_object().unwrap().clone());
        let (told, asked) = tokio::join!(
            claude.call("profile_launch", launch),
            answers(&core, false, "no")
        );
        assert_eq!(code(&told), "CONSENT_REFUSED");
        assert_eq!(asked["command"], wanted);
    }
    assert_eq!(ask(&core, "session_list", json!({})).await, json!([]));
}

/// A profile that goes without a proxy.
async fn profile(core: &TestCore) -> Value {
    let new = json!({ "name": "Mine", "engine": "aliasmode", "route_ids": [RouteId::DIRECT] });
    ask(core, "profile_create", new).await["profiles"][0]["id"].take()
}

async fn give(core: &TestCore, agent: &Agent, rights: Rights) {
    let update = json!({ "agent_id": agent.id, "rights": rights });
    ask(core, "agent_update", update).await;
}

async fn state(core: &TestCore) -> Value {
    ask(core, "session_list", json!({})).await[0].take()
}

/// Agents may work with its pages, but whatever the person has begun there is theirs.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_of_the_person_stays_theirs_when_agents_may_use_it() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let id = profile(&core).await;
    let managed = json!({ "profile_id": id, "patch": { "launch_mode": "managed" } });
    ask(&core, "profile_update", managed).await;
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "wait_s": 30 });
    ask(&core, "profile_launch", launch).await;
    let page = json!({ "profile_id": id, "url": "https://shop.example" });
    claude.call("page_navigate", page).await.unwrap();
    let stop = json!({ "profile_ids": [id] });
    let (told, asked) = tokio::join!(
        claude.call("profile_stop", stop.clone()),
        answers(&core, false, "no")
    );
    assert_eq!(code(&told), "CONSENT_REFUSED");
    assert_eq!(asked["command"], "profile_stop_delete");
    assert_eq!(state(&core).await["state"], "running");
    // Given to agents, it is one of theirs.
    let gives = json!({ "profile_id": id, "is_taken": false });
    ask(&core, "profile_take", gives).await;
    claude.call("profile_stop", stop).await.unwrap();
}

/// Whoever answers the question of an agent opens the profile for it, and nobody else does.
#[tokio::test(flavor = "multi_thread")]
async fn a_plain_start_after_that_of_an_agent_is_as_the_profile_says() {
    let core = core().await;
    let claude = agent(&core, "Claude", "all").await;
    let id = profile(&core).await;
    let launch = |more: Value| {
        let mut launch = json!({ "profile_ids": [id], "wait_s": 30 });
        let all = launch.as_object_mut().unwrap();
        all.extend(more.as_object().unwrap().clone());
        launch
    };
    let fails = async |problem: &str| {
        let failed = claude.json("profile_launch", launch(json!({}))).await;
        assert_eq!(failed[0]["problem"], problem, "{failed}");
    };
    let opens = async |more: Value| {
        let opened = ask(&core, "profile_launch", launch(more)).await[0].take();
        assert_eq!(opened["state"], "running", "{opened}");
        ask(&core, "profile_stop", json!({ "profile_ids": [id] })).await;
        until(&core, "session_list", json!({}), |list| *list == json!([])).await;
        opened["hold"].clone()
    };
    // The window has asked about the proxy, as it does before every start of theirs.
    fails("direct_asks").await;
    assert_eq!(opens(json!({ "allow_direct": true })).await, Value::Null);
    let quiet = json!({ "profile_id": id, "patch": { "skip_direct_prompt": true } });
    ask(&core, "profile_update", quiet).await;
    let place = json!({ "profile_id": id, "time_zone": "Asia/Tokyo" });
    ask(&core, "fingerprint_update", place).await;
    fails("geo").await;
    let answer = json!({ "on_geo_mismatch": "as_is" });
    assert_eq!(opens(answer.clone()).await, json!({ "who": "nobody" }));
    assert_eq!(opens(answer).await, Value::Null);
}

/// Another proxy closes the browser for a moment, and the person still has it.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_has_taken_stays_theirs_with_another_proxy() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let id = profile(&core).await;
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "wait_s": 30,
        "launch_mode": "managed" });
    ask(&core, "profile_launch", launch).await;
    let take = |is_taken: bool| json!({ "profile_id": id, "is_taken": is_taken });
    ask(&core, "profile_take", take(false)).await;
    ask(&core, "profile_take", take(true)).await;
    let since = state(&core).await["since"].take();
    let other = json!({ "profile_ids": [id], "route_id": RouteId::DIRECT, "only_now": true });
    ask(&core, "profile_reroute", other).await;
    let is_open_again = |list: &Value| list[0]["state"] == "running" && list[0]["since"] != since;
    let list = until(&core, "session_list", json!({}), is_open_again).await;
    assert_eq!(list[0]["hold"], json!({ "who": "person" }));
    let press = json!({ "profile_id": id, "keys": "Enter" });
    let refused = claude.call("page_press_key", press).await;
    assert_eq!(code(&refused), "PROFILE_WITH_PERSON");
    ask(&core, "profile_take", take(false)).await;
    let page = json!({ "profile_id": id, "url": "https://shop.example" });
    claude.call("page_navigate", page).await.unwrap();
}

/// What a yes is for is written into the question, even when it is nothing yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_about_an_extension_names_its_version() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let folder = core.dir.path().join("clock");
    std::fs::create_dir_all(&folder).unwrap();
    let manifest = r#"{ "manifest_version": 3, "name": "Clock", "version": "1.0" }"#;
    std::fs::write(folder.join("manifest.json"), manifest).unwrap();
    let clock = ask(&core, "extension_add", json!({ "source": folder })).await;
    let accept = json!({ "extension_id": clock["id"] });
    let (told, asked) = tokio::join!(
        claude.call("extension_accept_update", accept),
        answers(&core, true, "no")
    );
    told.unwrap();
    assert_eq!(asked["params"]["version"], "1.0");
    // The next version may ask for more.
    assert_eq!(asked["can_remember"], false);
}

/// The question said nothing about their browser: it was not theirs yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_does_not_close_what_the_person_has_taken_since() {
    let core = core().await;
    let claude = agent(&core, "Claude", "all").await;
    let id = profile(&core).await;
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "wait_s": 30 });
    claude.json("profile_launch", launch).await;
    let asks = Rights::all(Rule::Allow).with(Area::Open, Rule::Ask);
    give(&core, &claude, asks).await;
    let takes = async {
        let asks = |list: &Value| !list["asks"].as_array().unwrap().is_empty();
        until(&core, "agent_list", json!({}), asks).await;
        let takes = json!({ "profile_id": id, "is_taken": true });
        ask(&core, "profile_take", takes).await;
        answers(&core, true, "no").await
    };
    let stop = json!({ "profile_ids": [id] });
    let (told, asked) = tokio::join!(claude.call("profile_stop", stop), takes);
    assert_eq!(asked["command"], "profile_stop");
    assert_eq!(code(&told), "NEEDS_CONSENT");
    assert_eq!(state(&core).await["state"], "running");
}

/// Its browser opens for them, with its extensions, and they go online.
#[tokio::test(flavor = "multi_thread")]
async fn cookies_of_a_closed_profile_need_the_right_to_open_it() {
    let core = core().await;
    let claude = agent(&core, "Claude", "look").await;
    let id = profile(&core).await;
    let list = json!({ "profile_id": id });
    let told = claude.call("cookie_list", list.clone()).await;
    assert_eq!(code(&told), "NOT_ALLOWED");
    // It goes past every proxy, so that is asked about as well.
    give(&core, &claude, Rights::default()).await;
    let (told, asked) = tokio::join!(
        claude.call("cookie_list", list.clone()),
        answers(&core, true, "no")
    );
    told.unwrap();
    assert_eq!(asked["command"], "cookie_list_open_direct");
    // An open one gives nothing more away.
    give(&core, &claude, rights("look")).await;
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "wait_s": 30,
        "launch_mode": "managed" });
    ask(&core, "profile_launch", launch).await;
    claude.call("cookie_list", list).await.unwrap();
}

/// The person has seen what it does and has stopped it.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_gets_no_answer_it_may_not_have_any_more() {
    let slow = TestHooks::delay(CommandName::CookieExport, Duration::from_millis(500));
    let core = core_with(slow).await;
    let claude = agent(&core, "Claude", "all").await;
    let export = json!({ "profile_id": profile(&core).await });
    let soon = || tokio::time::sleep(Duration::from_millis(200));
    let forbids = async {
        soon().await;
        let less = Rights::all(Rule::Allow).with(Area::Cookies, Rule::Deny);
        give(&core, &claude, less).await;
    };
    let (told, ()) = tokio::join!(claude.call("cookie_export", export.clone()), forbids);
    assert!(told.as_ref().unwrap_err().contains("forbidden"), "{told:?}");
    give(&core, &claude, Rights::all(Rule::Allow)).await;
    let removes = async {
        soon().await;
        ask(&core, "agent_delete", json!({ "agent_id": claude.id })).await;
    };
    let (told, ()) = tokio::join!(claude.call("cookie_export", export), removes);
    assert!(told.as_ref().unwrap_err().contains("your key"), "{told:?}");
    let are_kept = |journal: &Value| journal.as_array().unwrap().len() == 2;
    let journal = until(&core, "agent_journal", json!({ "limit": 50 }), are_kept).await;
    for entry in journal.as_array().unwrap() {
        assert_eq!(entry["error"], "NOT_ALLOWED", "{entry}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_goes_on_when_the_agent_breaks_off() {
    let slow = TestHooks::delay(CommandName::GroupCreate, Duration::from_millis(500));
    let core = core_with(slow).await;
    let claude = agent(&core, "Claude", "work").await;
    let request = CallToolRequestParams::new("group_create")
        .with_arguments(json!({ "name": "Shops" }).as_object().unwrap().clone());
    let request = ClientRequest::CallToolRequest(CallToolRequest::new(request));
    let options = PeerRequestOptions::no_options();
    let call = claude.client.send_cancellable_request(request, options);
    let call = call.await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    call.cancel(None).await.unwrap();
    let is_kept = |journal: &Value| !journal.as_array().unwrap().is_empty();
    let journal = until(&core, "agent_journal", json!({ "limit": 50 }), is_kept).await;
    assert_eq!(journal[0].get("error"), None, "{journal}");
    let groups = ask(&core, "group_list", json!({})).await;
    assert_eq!(groups[0]["name"], "Shops");
}

/// Some profiles go without a proxy, and nobody is asked about it any more.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_without_the_right_opens_nothing_that_goes_without_a_proxy() {
    let core = core().await;
    let rights = Rights::all(Rule::Allow).with(Area::Direct, Rule::Deny);
    let claude = agent(&core, "Claude", "all").await;
    let update = json!({ "agent_id": claude.id, "rights": rights });
    ask(&core, "agent_update", update).await;
    let new = json!({ "name": "Mine", "engine": "aliasmode", "route_ids": [RouteId::DIRECT] });
    let id = ask(&core, "profile_create", new).await["profiles"][0]["id"].take();
    let launch = json!({ "profile_ids": [id], "wait_s": 30 });
    // It would run into the question to the person.
    let asks = claude.json("profile_launch", launch.clone()).await;
    assert_eq!(asks[0]["state"], "failed", "{asks}");
    let quiet = json!({ "profile_id": id, "patch": { "skip_direct_prompt": true } });
    ask(&core, "profile_update", quiet).await;
    let told = claude.call("profile_launch", launch.clone()).await;
    assert_eq!(code(&told), "NOT_ALLOWED");
    // The person opens it, and what is open already gives nothing more away.
    ask(&core, "profile_launch", launch.clone()).await;
    let opened = claude.json("profile_launch", launch).await;
    assert_eq!(opened[0]["state"], "running", "{opened}");
}

/// The texts themselves are too secret to be shown.
#[tokio::test(flavor = "multi_thread")]
async fn the_person_hears_whose_servers_and_cookies_an_agent_brings() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let id = profile(&core).await;
    // Which half is the address depends on what the agent says about it.
    let list = "1.1.1.1:80:ada:hunter2\n2.2.2.2:90:3.3.3.3:91\nnot a proxy";
    let list = json!({ "text": list, "unclear": "login_first" });
    let (told, asked) = tokio::join!(
        claude.call("route_import", list),
        answers(&core, false, "no")
    );
    assert_eq!(code(&told), "CONSENT_REFUSED");
    let servers = &asked["params"]["servers"];
    assert_eq!(servers, &json!(["1.1.1.1:80", "3.3.3.3:91"]));
    let cookie = |site: &str, name: &str| json!({ "name": name, "value": "hunter2", "domain": site, "path": "/" });
    let cookies = json!([
        cookie(".shop.example", "a"),
        cookie(".shop.example", "b"),
        cookie("bank.example", "c")
    ]);
    let cookies = json!({ "profile_id": id, "text": cookies.to_string() });
    let (_, asked) = tokio::join!(
        claude.call("cookie_import", cookies),
        answers(&core, false, "no")
    );
    let sites = &asked["params"]["sites"];
    assert_eq!(sites, &json!(["bank.example", "shop.example"]));
    assert!(!asked.to_string().contains("hunter2"), "{asked}");
}

/// An agent may say it all the time, and the person must not learn to press "Allow".
#[tokio::test(flavor = "multi_thread")]
async fn a_start_without_a_proxy_is_asked_about_only_where_there_is_none() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let nobody = json!({ "kind": "proxy", "protocol": "socks5", "host": "127.0.0.1", "port": 9 });
    let route = ask(&core, "route_create", nobody).await["id"].take();
    let new = json!({ "name": "Shop", "engine": "aliasmode", "route_ids": [route] });
    let shop = ask(&core, "profile_create", new).await["profiles"][0]["id"].take();
    let launch = |ids: Value| json!({ "profile_ids": ids, "allow_direct": true, "wait_s": 30 });
    let opened = claude.json("profile_launch", launch(json!([shop]))).await;
    assert_eq!(opened[0]["state"], "failed", "{opened}");
    let mine = profile(&core).await;
    let (told, asked) = tokio::join!(
        claude.call("profile_launch", launch(json!([shop, mine]))),
        answers(&core, false, "no")
    );
    assert_eq!(code(&told), "CONSENT_REFUSED");
    assert_eq!(asked["command"], "profile_launch_direct");
}

/// The question shows neither of the passwords, but a yes to one is no yes to the other.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_with_another_password_is_another_question() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let one = json!({ "kind": "proxy", "protocol": "socks5", "host": "a.example", "port": 1080,
        "login": "ada", "password": "one" });
    let mut two = one.clone();
    two["password"] = json!("two");
    // The first one again, with its parameters in another order.
    let mut again = json!({ "password": "one", "login": "ada" });
    for (name, value) in one.as_object().unwrap() {
        again[name] = value.clone();
    }
    let calls = futures::future::join_all(
        [one, two, again].map(|params| claude.call("route_create", params)),
    );
    let refuses = async {
        let asks = |list: &Value| list["asks"].as_array().unwrap().len() > 1;
        until(&core, "agent_list", json!({}), asks).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let asks = ask(&core, "agent_list", json!({})).await["asks"].take();
        for asked in asks.as_array().unwrap() {
            assert_eq!(asked["params"]["password"], "…");
            answers(&core, false, "no").await;
        }
        asks.as_array().unwrap().len()
    };
    let (told, asked) = tokio::join!(calls, refuses);
    assert_eq!(asked, 2);
    assert!(told.iter().all(|told| code(told) == "CONSENT_REFUSED"));
}

/// The site in the question is that of the tab the agent is about to touch.
#[tokio::test(flavor = "multi_thread")]
async fn the_person_is_asked_about_the_tab_in_front() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let new = json!({ "name": "Mine", "engine": "aliasmode", "route_ids": [RouteId::DIRECT] });
    let id = ask(&core, "profile_create", new).await["profiles"][0]["id"].take();
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "wait_s": 30,
        "launch_mode": "managed" });
    ask(&core, "profile_launch", launch).await;
    let first = json!({ "profile_id": id, "url": "https://one.example/a" });
    ask(&core, "page_navigate", first).await;
    let second = json!({ "profile_id": id, "url": "https://ada:hunter2@two.example/b" });
    ask(&core, "tab_open", second).await;
    let gives = json!({ "profile_id": id, "is_taken": false });
    ask(&core, "profile_take", gives).await;
    let script = json!({ "profile_id": id, "script": "return 1" });
    let (told, asked) = tokio::join!(
        claude.call("page_evaluate", script),
        answers(&core, true, "no")
    );
    told.unwrap();
    assert_eq!(asked["site"], "https://two.example");

    // Or the one it goes to.
    let asks = Rights::default().with(Area::UsePages, Rule::Ask);
    give(&core, &claude, asks).await;
    let to = json!({ "profile_id": id, "url": " three.example/c?user=ada" });
    for command in ["page_navigate", "tab_open"] {
        let (told, asked) =
            tokio::join!(claude.call(command, to.clone()), answers(&core, true, "no"));
        told.unwrap();
        assert_eq!(asked["site"], "https://three.example", "{command}");
    }
    let is_kept = |journal: &Value| journal[1]["command"] == "page_navigate";
    let journal = until(&core, "agent_journal", json!({ "limit": 50 }), is_kept).await;
    let sites = [0, 1].map(|ix| &journal[ix]["site"]);
    assert_eq!(sites, ["https://three.example"; 2]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_changes_their_mind_about_an_agent() {
    let core = core().await;
    let claude = agent(&core, "Claude", "look").await;
    claude.call("profile_list", json!({})).await.unwrap();
    let new = json!({ "name": "A", "engine": "aliasmode", "route_ids": [] });
    let told = claude.call("profile_create", new.clone()).await;
    assert_eq!(code(&told), "NOT_ALLOWED");
    let update = json!({ "agent_id": claude.id, "rights": rights("work") });
    ask(&core, "agent_update", update).await;
    claude.call("profile_create", new).await.unwrap();
    let wrong = claude
        .call("profile_get", json!({ "profile_id": "nobody" }))
        .await;
    assert_eq!(code(&wrong), "VALIDATION_ERROR");

    // Another key, and the old one opens nothing.
    let renewed = ask(&core, "agent_renew", json!({ "agent_id": claude.id })).await;
    let request = || {
        claude
            .client
            .call_tool(CallToolRequestParams::new("group_list"))
    };
    assert!(request().await.is_err());
    let key = renewed["key"].as_str().unwrap().to_owned();
    assert!(
        key.starts_with("hpmcp_")
            && key.len() == 49
            && key.ends_with(renewed["agent"]["hint"].as_str().unwrap())
    );
    assert!(come_in(&core, &key).await.is_some());

    // It is shown out while it waits for an answer.
    let cursor = agent(&core, "Cursor", "work").await;
    let shows_out = async {
        let asks = |list: &Value| !list["asks"].as_array().unwrap().is_empty();
        until(&core, "agent_list", json!({}), asks).await;
        ask(&core, "agent_delete", json!({ "agent_id": cursor.id })).await;
    };
    let (told, ()) = tokio::join!(cursor.call("trash_empty", json!({})), shows_out);
    assert_eq!(code(&told), "CONSENT_REFUSED");
    let is_kept = |journal: &Value| journal.to_string().contains("Cursor");
    until(&core, "agent_journal", json!({ "limit": 50 }), is_kept).await;
}

/// Neither its making nor what was done with it, and not its name either.
#[tokio::test(flavor = "multi_thread")]
async fn the_journal_does_not_know_of_disposable_profiles() {
    let core = core().await;
    let helper = agent(&core, "Helper", "work").await;
    let new = |name, kind| json!({ "name": name, "engine": "aliasmode", "kind": kind });
    let made = helper.json("profile_create", new("Shop", "persistent"));
    let kept = made.await["profiles"][0]["id"].take();
    let made = helper.json("profile_create", new("Guest", "disposable"));
    let guest = made.await["profiles"][0]["id"].take();
    let copy = json!({ "profile_id": kept, "name": "Guest too", "kind": "disposable" });
    helper.json("profile_clone", copy).await;
    helper
        .json("profile_get", json!({ "profile_id": guest }))
        .await;
    helper.json("group_list", json!({})).await;
    let is_over = |journal: &Value| journal.to_string().contains("group_list");
    let journal = until(&core, "agent_journal", json!({ "limit": 50 }), is_over).await;
    let told = journal.as_array().unwrap().iter();
    let told: Vec<_> = told
        .map(|entry| (&entry["command"], &entry["profile_ids"]))
        .collect();
    let command = |name| json!(name);
    let (list, clone, create) = (
        command("group_list"),
        command("profile_clone"),
        command("profile_create"),
    );
    let of_kept = json!([kept]);
    assert_eq!(
        told,
        [(&list, &json!([])), (&clone, &of_kept), (&create, &of_kept)]
    );
    assert!(!journal.to_string().contains("Guest"), "{journal}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_switch_stops_everybody_at_once() {
    let core = core().await;
    let claude = agent(&core, "Claude", "work").await;
    let waits = claude
        .client
        .call_tool(CallToolRequestParams::new("trash_empty"));
    let switches = async {
        let asks = |list: &Value| !list["asks"].as_array().unwrap().is_empty();
        until(&core, "agent_list", json!({}), asks).await;
        let since = Instant::now();
        ask(
            &core,
            "settings_general_set",
            json!({ "db": { "mcp.enabled": false } }),
        )
        .await;
        assert!(since.elapsed() < Duration::from_secs(2));
    };
    let (told, ()) = tokio::join!(waits, switches);
    assert!(told.is_err() || told.unwrap().is_error == Some(true));
    let list = ask(&core, "agent_list", json!({})).await;
    assert_eq!(
        (&list["door"]["state"], &list["asks"]),
        (&json!("closed"), &json!([]))
    );

    // Somebody else has taken the port meanwhile: the other door still opens.
    let port = u16::try_from(list["port"].as_u64().unwrap()).unwrap();
    let taken = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    ask(
        &core,
        "settings_general_set",
        json!({ "db": { "mcp.enabled": true } }),
    )
    .await;
    let door = ask(&core, "agent_list", json!({})).await["door"].take();
    assert_eq!(door, json!({ "state": "open", "problem": "taken" }));
    drop(taken);
    ask(
        &core,
        "settings_general_set",
        json!({ "db": { "mcp.enabled": true } }),
    )
    .await;
    let door = ask(&core, "agent_list", json!({})).await["door"].take();
    assert_eq!(door, json!({ "state": "open" }));
}
