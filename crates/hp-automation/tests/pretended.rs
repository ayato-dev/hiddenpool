//! What no real browser does on demand: here one is pretended at the other end of the channel.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use hp_automation::{Click, DriveError, Driver, Language};
use hp_domain::identity::{PhoneView, ScreenSize};
use hp_domain::page::{Point, Scroll, Target};
use hp_platform::pipe::{ClientEnd, PipeClient, PipeServer, ServerEnd, pipe_name};
use hp_platform::process::Channel;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

const SOON: Duration = Duration::from_secs(5);
/// How long the page thinks about a snapshot, and a new tab about its first question.
const THINKS: Duration = Duration::from_millis(50);
const CRASH: &str = "chrome://crash";
/// The answer to this is longer than anybody reads.
const LONG: &str = "long";

/// Both ends of one way.
async fn pipe() -> (ServerEnd, ClientEnd) {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = pipe_name(&format!("{}-{count}", std::process::id()), "pretended");
    let mut server = PipeServer::bind(&name).unwrap();
    let (ours, theirs) = tokio::join!(server.accept(), PipeClient::connect(&name, SOON));
    (ours.unwrap(), theirs.unwrap())
}

/// A Chromium with one tab. Its page consists of `frames`, and every time somebody looks at it
/// there is one more button.
async fn browser(frames: Value) -> Driver {
    pretend(frames, None).await.0
}

/// The same browser, and everything it was told: it works until its channel is closed.
async fn pretend(frames: Value, phone: Option<PhoneView>) -> (Driver, JoinHandle<Vec<Value>>) {
    let (to, reads) = pipe().await;
    let (from, writes) = pipe().await;
    let work = tokio::spawn(work(reads, writes, frames));
    let channel = Channel { to, from };
    let driver = Driver::connect(channel, Language::Cdp, phone, [7; 32], SOON);
    (driver.await.unwrap(), work)
}

async fn work(reads: ClientEnd, mut writes: ClientEnd, frames: Value) -> Vec<Value> {
    let mut reads = BufReader::new(reads);
    let mut question = Vec::new();
    let mut heard = Vec::new();
    while let Ok(1..) = reads.read_until(0, &mut question).await {
        question.pop();
        let asked: Value = serde_json::from_slice(&question).unwrap();
        question.clear();
        let method = asked["method"].as_str().unwrap();
        let result = match method {
            "Page.getFrameTree" => json!({ "frameTree": frames }),
            "Page.enable" => {
                sleep(THINKS).await;
                json!({})
            }
            "Page.createIsolatedWorld" => json!({ "executionContextId": 1 }),
            "Runtime.evaluate" => {
                let script = asked["params"]["expression"].as_str().unwrap();
                json!({ "result": { "value": look(script).await } })
            }
            _ => json!({}),
        };
        let target = json!({ "type": "page", "targetId": "T", "url": "about:blank" });
        let target = json!({ "targetInfo": target, "targetId": "T", "sessionId": "S" });
        let event = match method {
            "Target.setDiscoverTargets" => {
                Some(json!({ "method": "Target.targetCreated", "params": target }))
            }
            // A phone is told of its tabs by itself.
            "Target.attachToTarget" | "Target.setAutoAttach" if asked["sessionId"].is_null() => {
                Some(json!({ "method": "Target.attachedToTarget", "params": target }))
            }
            "Page.navigate" if asked["params"]["url"] == CRASH => {
                Some(json!({ "method": "Target.targetCrashed", "params": target }))
            }
            "Page.navigate" => {
                Some(json!({ "method": "Inspector.targetReloadedAfterCrash", "sessionId": "S" }))
            }
            // The page asks something as soon as the button is down.
            "Input.dispatchMouseEvent" if asked["params"]["type"] == "mousePressed" => {
                let question = json!({ "type": "alert", "message": "?" });
                let method = "Page.javascriptDialogOpening";
                Some(json!({ "method": method, "sessionId": "S", "params": question }))
            }
            _ => None,
        };
        let answer = json!({ "id": asked["id"], "result": result });
        heard.push(asked);
        for message in std::iter::once(answer).chain(event) {
            let bytes = [message.to_string().as_bytes(), &[0]].concat();
            if writes.write_all(&bytes).await.is_err() {
                // Nobody waits for it any more.
                return heard;
            }
            // Whoever has asked hears the answer before anything else happens.
            sleep(THINKS / 5).await;
        }
    }
    heard
}

/// What the script beside the page says.
async fn look(script: &str) -> Value {
    if script == LONG {
        return json!("x".repeat(65 << 20));
    }
    let Some(about) = script.trim_end_matches(')').rsplit_once(".snapshot(") else {
        return json!({
            "width": 800, "height": 600, "left": 0, "top": 0, "whole": 600, "title": "",
            "is_hidden": false, "stage": "complete",
        });
    };
    sleep(THINKS).await;
    let about: Value = serde_json::from_str(about.1).unwrap();
    let next = about["next"].as_u64().unwrap();
    let line = format!("- button e{next}");
    json!({ "lines": [line], "next": next + 1, "is_cut": false, "title": "" })
}

fn page() -> Value {
    json!({ "frame": { "id": "T", "url": "about:blank" } })
}

#[tokio::test]
async fn two_who_look_at_once_do_not_give_one_number_twice() {
    let driver = browser(page()).await;
    let tab = driver.first_tab().await.unwrap();
    let (one, other) = tokio::join!(tab.snapshot(false, 10), tab.snapshot(false, 10));
    assert_ne!(one.unwrap().elements, other.unwrap().elements);
}

#[tokio::test]
async fn a_page_without_frames_is_a_mistake_and_no_crash() {
    let driver = browser(json!({})).await;
    let tab = driver.first_tab().await.unwrap();
    let seen = tab.view().await;
    assert!(matches!(seen, Err(DriveError::Nonsense(_))), "{seen:?}");
}

#[tokio::test]
async fn a_wheel_stops_however_far_it_is_to_turn() {
    let driver = browser(page()).await;
    let tab = driver.first_tab().await.unwrap();
    // The clock jumps ahead whenever there is nothing to do.
    tokio::time::pause();
    for down in [1e300, -1e300] {
        let scroll = Scroll::By { down, right: 0. };
        let turned = timeout(Duration::from_secs(60), tab.scroll(&scroll)).await;
        turned.unwrap().unwrap();
    }
}

#[tokio::test]
async fn a_tab_that_is_ready_too_late_does_not_keep_the_channel() {
    let (driver, work) = pretend(page(), None).await;
    // The tab has been asked its first question and thinks.
    sleep(THINKS / 2).await;
    drop(driver);
    let is_over = timeout(SOON, work).await.is_ok();
    assert!(is_over, "the browser still waits for somebody");
}

#[tokio::test]
async fn an_answer_that_is_too_long_is_not_the_end_of_the_channel() {
    let driver = browser(page()).await;
    let tab = driver.first_tab().await.unwrap();
    let long = tab.evaluate(LONG, Duration::from_secs(2)).await;
    assert!(matches!(long, Err(DriveError::Silent(_))), "{long:?}");
    tab.view().await.unwrap();
}

#[tokio::test]
async fn a_button_is_let_go_when_a_question_of_the_page_is_in_the_way() {
    let (driver, work) = pretend(page(), None).await;
    let tab = driver.first_tab().await.unwrap();
    let at = Target::Point(Point { x: 9., y: 9. });
    let clicked = tab.click(&at, &Click::default()).await.unwrap();
    assert!(clicked.dialog.is_some());
    drop((driver, tab));
    let heard = timeout(SOON, work).await.unwrap().unwrap();
    let kinds = heard
        .iter()
        .filter_map(|asked| asked["params"]["type"].as_str());
    let kinds: Vec<_> = kinds.filter(|kind| *kind != "mouseMoved").collect();
    assert_eq!(kinds, ["mousePressed", "mouseReleased"]);
}

/// The person may take the profile over in the middle of it.
#[tokio::test]
async fn the_mouse_of_the_person_is_a_finger_again_after_that_of_an_agent() {
    let size = |height| ScreenSize { width: 412, height };
    let phone = PhoneView {
        page: size(700),
        screen: size(915),
        density: 26_250,
        zoom: 100,
        iphone: None,
    };
    let long = Click {
        count: 3,
        ..Click::default()
    };
    for breaks_off_after in [300, 500, 700, 5000] {
        let (driver, work) = pretend(page(), Some(phone.clone())).await;
        let tab = driver.first_tab().await.unwrap();
        let at = Target::Point(Point { x: 9., y: 9. });
        let patience = Duration::from_millis(breaks_off_after);
        let done = timeout(patience, tab.click(&at, &long)).await;
        // Whatever is held is let go apart from it.
        sleep(THINKS).await;
        drop((driver, tab));
        let heard = timeout(SOON, work).await.unwrap().unwrap();
        let methods: Vec<_> = heard.iter().map(|asked| &asked["method"]).collect();
        let last = methods
            .iter()
            .rposition(|method| *method == "Input.dispatchTouchEvent");
        let Some(last) = last else {
            assert!(done.is_err(), "no finger at all");
            continue;
        };
        assert_eq!(heard[last]["params"]["type"], "touchEnd");
        let finger = json!("Emulation.setEmitTouchEventsForMouse");
        assert!(methods[last..].contains(&&finger), "{methods:?}");
    }
}

#[tokio::test]
async fn a_tab_that_has_crashed_comes_back_when_it_is_loaded_again() {
    let driver = browser(page()).await;
    let old = driver.first_tab().await.unwrap();
    old.set_out(CRASH).await.unwrap();
    let gone = async {
        while !driver.tabs().is_empty() {
            sleep(THINKS).await;
        }
    };
    timeout(SOON, gone).await.unwrap();
    old.set_out("https://a.example").await.unwrap();
    let new = driver.first_tab().await.unwrap();
    assert_ne!(new.id(), old.id());
    new.view().await.unwrap();
    assert!(matches!(old.view().await, Err(DriveError::Closed)));
}
