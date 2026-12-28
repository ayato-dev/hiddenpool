//! Pages of open profiles in the hands of agents, with a made-up browser.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{TestCore, test_core, ui_env};
use hp_domain::command::{Caller, Command, CommandBus as _, Envelope, Reply};
use hp_domain::error::ErrorCode;
use hp_domain::id::RequestId;
use hp_domain::profile::EngineId;
use hp_domain::{AgentId, RouteId};
use hp_engines::Packages;
use serde_json::{Value, json};

fn agent(name: &str) -> Caller {
    Caller::Mcp {
        agent_id: AgentId::new(),
        name: name.to_owned(),
    }
}

async fn send(
    core: &TestCore,
    caller: &Caller,
    name: &str,
    params: Value,
) -> Result<Value, ErrorCode> {
    let envelope = Envelope {
        request_id: RequestId::new(),
        caller: caller.clone(),
        command: Command::from_json(name, params, caller).unwrap(),
        confirmed: true,
    };
    match core.dispatch(envelope).await {
        Ok(Reply::Done(value)) => Ok(value),
        Ok(other) => panic!("{name}: {other:?}"),
        Err(error) => Err(error.code),
    }
}

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

/// A core with one profile.
async fn with_profile() -> (TestCore, Value) {
    let core = test_core().await;
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join(hp_engines::ENGINES);
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    let new = json!({ "name": "Shop", "engine": "aliasmode", "route_ids": [RouteId::DIRECT] });
    let id = ask(&core, "profile_create", new).await["profiles"][0]["id"].take();
    (core, id)
}

async fn launch(core: &TestCore, caller: &Caller, id: &Value) -> Value {
    let launch = json!({ "profile_ids": [id], "allow_direct": true, "wait_s": 30 });
    let mut sessions = send(core, caller, "profile_launch", launch).await.unwrap();
    assert_eq!(sessions[0]["state"], "running", "{sessions}");
    sessions[0].take()
}

async fn hold(core: &TestCore) -> Value {
    ask(core, "session_list", json!({})).await[0]["hold"].take()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_works_with_the_pages_of_a_profile() {
    let (core, id) = with_profile().await;
    let claude = agent("Claude");
    let on = |params: Value| {
        let mut params = params;
        params["profile_id"] = id.clone();
        params
    };
    let closed = send(&core, &claude, "tab_list", on(json!({}))).await;
    assert_eq!(closed, Err(ErrorCode::ProfileNotRunning));
    assert_eq!(
        launch(&core, &claude, &id).await["hold"],
        json!({ "who": "nobody" })
    );

    let tabs = send(&core, &claude, "tab_list", on(json!({})))
        .await
        .unwrap();
    assert_eq!(
        (tabs[0]["tab_id"].as_str(), tabs.as_array().unwrap().len()),
        (Some("t1"), 1)
    );
    let page = json!({ "url": "shop.example/cart" });
    let page = send(&core, &claude, "page_navigate", on(page))
        .await
        .unwrap();
    assert_eq!(page["url"], "https://shop.example/cart");
    let snapshot = send(&core, &claude, "page_snapshot", on(json!({})))
        .await
        .unwrap();
    assert_eq!(
        snapshot["elements"],
        "- button \"Go\" e1\n- textbox \"Name\" e2"
    );
    let typed = json!({ "ref": "e2", "text": "Ada", "submit": true });
    let typed = send(&core, &claude, "page_type", on(typed)).await.unwrap();
    assert_eq!(typed["target"]["name"], "Go");
    let clicked = send(&core, &claude, "page_click", on(json!({ "ref": "e1" }))).await;
    assert_eq!(clicked.unwrap()["has_navigated"], false);
    let text = send(
        &core,
        &claude,
        "page_text",
        on(json!({ "offset": 19, "limit": 3 })),
    )
    .await;
    let text = text.unwrap();
    assert_eq!((&text["text"], &text["next"]), (&json!("Ada"), &json!(22)));

    let open = json!({ "url": "http://127.0.0.1:9/" });
    let second = send(&core, &claude, "tab_open", on(open)).await.unwrap();
    assert_eq!(second["tab_id"], "t2");
    let close = on(json!({ "tab_id": "t2" }));
    send(&core, &claude, "tab_close", close.clone())
        .await
        .unwrap();
    let last = on(json!({ "tab_id": "t1" }));
    let wrong = [
        ("tab_close", close, ErrorCode::TabNotFound),
        // The browser would close with it.
        ("tab_close", last, ErrorCode::PageProblem),
        // Its own tab is gone, and nobody chooses another one for it.
        ("page_text", on(json!({})), ErrorCode::TabNotFound),
        (
            "page_navigate",
            on(json!({ "url": "file:///C:/" })),
            ErrorCode::ValidationError,
        ),
        (
            "page_click",
            on(json!({ "tab_id": "t1" })),
            ErrorCode::ValidationError,
        ),
        (
            "page_click",
            on(json!({ "tab_id": "t1", "ref": "e9" })),
            ErrorCode::PageProblem,
        ),
        (
            "page_press_key",
            on(json!({ "keys": "Any" })),
            ErrorCode::PageProblem,
        ),
        (
            "page_wait_for",
            on(json!({ "text": "a", "url": "b" })),
            ErrorCode::ValidationError,
        ),
        (
            "dialog_respond",
            on(json!({ "accept": true })),
            ErrorCode::PageProblem,
        ),
    ];
    for (name, params, code) in wrong {
        assert_eq!(
            send(&core, &claude, name, params.clone()).await,
            Err(code),
            "{name} {params}"
        );
    }
}

/// Whoever types an address into the start page goes to files of the computer and past the proxy.
#[tokio::test(flavor = "multi_thread")]
async fn the_pages_of_the_browser_itself_are_not_for_agents() {
    let (core, id) = with_profile().await;
    let claude = agent("Claude");
    launch(&core, &claude, &id).await;
    let call = async |name: &str, mut params: Value| {
        params["profile_id"] = id.clone();
        send(&core, &claude, name, params).await
    };
    let types = json!({ "x": 9, "y": 9, "text": "file:///C:/a.txt", "submit": true });
    for (name, params) in [
        ("page_type", types.clone()),
        ("page_press_key", json!({ "keys": "a" })),
        ("page_click", json!({ "ref": "e2" })),
        ("page_scroll", json!({ "to": "bottom" })),
        ("page_evaluate", json!({ "script": "return 1" })),
        ("page_text", json!({})),
        ("page_snapshot", json!({})),
        ("page_screenshot", json!({})),
        ("page_wait_for", json!({ "text": "a" })),
    ] {
        assert_eq!(
            call(name, params).await,
            Err(ErrorCode::PageProblem),
            "{name}"
        );
    }
    let is_untouched = async || {
        let tab = call("tab_list", json!({})).await.unwrap()[0].take();
        assert_eq!(
            (&tab["url"], &tab["title"]),
            (&json!("chrome://newtab/"), &json!(""))
        );
    };
    is_untouched().await;

    // It goes elsewhere from there.
    call("page_go", json!({ "direction": "reload" }))
        .await
        .unwrap();
    let site = json!({ "url": "https://back.example/" });
    call("page_navigate", site).await.unwrap();
    call("page_snapshot", json!({})).await.unwrap();
    // This site leads back while the mouse is on its way.
    assert_eq!(call("page_type", types).await, Err(ErrorCode::PageProblem));
    is_untouched().await;
}

/// Agents send several calls at once, and none of them knows of the others.
#[tokio::test(flavor = "multi_thread")]
async fn one_tab_stays_however_many_are_closed_at_once() {
    let (core, id) = with_profile().await;
    let claude = agent("Claude");
    launch(&core, &claude, &id).await;
    let on = json!({ "profile_id": id });
    send(&core, &claude, "tab_open", on.clone()).await.unwrap();
    let close = |tab: &str| {
        let close = json!({ "profile_id": id, "tab_id": tab });
        send(&core, &claude, "tab_close", close)
    };
    let (one, other) = tokio::join!(close("t1"), close("t2"));
    let refused = [one, other].into_iter().filter_map(Result::err);
    assert_eq!(refused.collect::<Vec<_>>(), [ErrorCode::PageProblem]);
    let tabs = send(&core, &claude, "tab_list", on).await.unwrap();
    assert_eq!(tabs.as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_has_one_master_and_the_person_comes_first() {
    let (core, id) = with_profile().await;
    let (claude, cursor) = (agent("Claude"), agent("Cursor"));
    launch(&core, &claude, &id).await;
    let on = json!({ "profile_id": id });
    let shop = json!({ "profile_id": id, "url": "https://shop.example" });
    send(&core, &claude, "page_navigate", shop).await.unwrap();
    let press = json!({ "profile_id": id, "keys": "Enter" });
    send(&core, &claude, "page_press_key", press.clone())
        .await
        .unwrap();
    assert_eq!(
        hold(&core).await,
        json!({ "who": "agent", "name": "Claude" })
    );
    let other = send(&core, &cursor, "page_press_key", press.clone()).await;
    assert_eq!(other, Err(ErrorCode::ProfileWithOtherAgent));
    // Nor does it close what the first one works in.
    let close = json!({ "profile_ids": [id], "force": true });
    let other = send(&core, &cursor, "profile_stop", close).await;
    assert_eq!(other, Err(ErrorCode::ProfileWithOtherAgent));
    let reroute = json!({ "profile_ids": [id], "route_id": RouteId::DIRECT });
    let other = send(&core, &cursor, "profile_reroute", reroute).await;
    assert_eq!(other, Err(ErrorCode::ProfileWithOtherAgent));
    // Looking does no harm.
    send(&core, &cursor, "page_snapshot", on.clone())
        .await
        .unwrap();

    // Whatever an agent is doing is broken off at once.
    let since = Instant::now();
    let never = json!({ "profile_id": id, "text": "never", "timeout_s": 45 });
    let waits = send(&core, &claude, "page_wait_for", never);
    let takes = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        ask(
            &core,
            "profile_take",
            json!({ "profile_id": id, "is_taken": true }),
        )
        .await
    };
    let (waited, _) = tokio::join!(waits, takes);
    assert_eq!(waited, Err(ErrorCode::ProfileWithPerson));
    assert!(since.elapsed() < Duration::from_secs(5));
    assert_eq!(hold(&core).await, json!({ "who": "person" }));
    let refused = send(&core, &claude, "page_press_key", press.clone()).await;
    assert_eq!(refused, Err(ErrorCode::ProfileWithPerson));
    ask(
        &core,
        "profile_take",
        json!({ "profile_id": id, "is_taken": false }),
    )
    .await;
    send(&core, &cursor, "page_press_key", press.clone())
        .await
        .unwrap();

    // An agent asks the person for something only they can do.
    let over = json!({ "profile_id": id, "reason": "A captcha" });
    let refused = send(&core, &claude, "profile_hand_over", over.clone()).await;
    assert_eq!(refused, Err(ErrorCode::ProfileWithOtherAgent));
    send(&core, &cursor, "profile_hand_over", over)
        .await
        .unwrap();
    assert_eq!(hold(&core).await["reason"], "A captcha");
    let wait = json!({ "profile_id": id, "timeout_s": 1 });
    let waited = send(&core, &cursor, "profile_wait_for_person", wait.clone()).await;
    assert_eq!(waited.unwrap(), json!({ "given_back": false }));
    let waits = send(
        &core,
        &cursor,
        "profile_wait_for_person",
        json!({ "profile_id": id }),
    );
    let gives = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        ask(
            &core,
            "profile_take",
            json!({ "profile_id": id, "is_taken": false }),
        )
        .await
    };
    let (waited, _) = tokio::join!(waits, gives);
    assert_eq!(waited.unwrap(), json!({ "given_back": true }));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_opened_by_a_person_is_theirs() {
    let (core, id) = with_profile().await;
    let session = launch(&core, &Caller::Ui, &id).await;
    assert_eq!(session["hold"], Value::Null);
    let on = json!({ "profile_id": id });
    let refused = send(&core, &agent("Claude"), "page_snapshot", on.clone()).await;
    assert_eq!(refused, Err(ErrorCode::ProfileNotManaged));

    // Unless they have set it so in the profile.
    ask(&core, "profile_stop", json!({ "profile_ids": [id] })).await;
    let since = Instant::now();
    while ask(&core, "session_list", json!({})).await != json!([]) {
        assert!(since.elapsed() < Duration::from_secs(20));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let managed = json!({ "profile_id": id, "patch": { "launch_mode": "managed" } });
    ask(&core, "profile_update", managed).await;
    let session = launch(&core, &Caller::Ui, &id).await;
    assert_eq!(session["hold"], json!({ "who": "nobody" }));
    send(&core, &agent("Claude"), "tab_list", on).await.unwrap();
}

/// A browser with a channel ends with the program, so it is closed as a person would do it.
#[tokio::test(flavor = "multi_thread")]
async fn a_managed_browser_is_closed_before_the_program_ends() {
    let (core, id) = with_profile().await;
    let keep = json!({ "file": { "app": { "keep_browsers_on_exit": true } } });
    ask(&core, "settings_general_set", keep).await;
    launch(&core, &agent("Claude"), &id).await;
    let quit = Envelope {
        request_id: RequestId::new(),
        caller: Caller::Ui,
        command: Command::from_json("app_quit", json!({}), &Caller::Ui).unwrap(),
        confirmed: true,
    };
    core.dispatch(quit).await.unwrap();
    let ends = core.shutdown_signal().wait();
    tokio::time::timeout(Duration::from_secs(20), ends)
        .await
        .unwrap();
    let state = std::fs::read(core.dir.path().join("run/state.json")).unwrap();
    let state: Value = serde_json::from_slice(&state).unwrap();
    assert_eq!(state["sessions"], json!([]), "it is left to the next start");
}
