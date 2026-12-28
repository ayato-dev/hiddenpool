//! Real browsers behind a proxy and a VPN of this computer. Opens windows and needs installed browsers,
//! so it runs only when asked: `HIDDENPOOL_BROWSERS=<the folder with "engines">
//! cargo test -p hp-core --all-features --test real_browsers -- --ignored --test-threads 1`.
//! With `HIDDENPOOL_HEADLESS=1` the browsers open no windows; the checks about windows need them.
//! `HIDDENPOOL_NO_CARD=1` is for a computer without a graphics card. The monitor has to be at least
//! 1920 × 1080, on a Mac 1440 × 900.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stderr,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{TestCore, core_with_real_browsers, env_for, put_base, test_core, ui_env};
use hp_domain::AgentId;
use hp_domain::command::{Caller, Command, CommandBus as _, Envelope, OperationOutcome, Reply};
use hp_domain::error::ErrorCode;
use hp_domain::id::RequestId;
use hp_domain::identity::{Machine, ReplaceReason};
use hp_domain::session::{Session, SessionState};
use hp_fingerprint::sample::Entry;
use hp_net::world::{Kind, Outside, proxy, vpn};
use hp_platform::process::Process;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::sync::watch;

const BERLIN: Entry = Entry {
    ip: Ipv4Addr::new(198, 51, 100, 1),
    country: "DE",
    city: "Berlin",
    point: (13.4, 52.52),
    network: "Example Net",
};
const PATIENCE: Duration = Duration::from_secs(60);

/// A name that everybody knows: a browser that looks it up past its way finds it. Here it is
/// another server.
const CALLS: &str = "stun.l.google.com";

/// Tells what a site can see, shows that it is alive, and knocks on this computer. Begins to
/// call somebody when the server says so.
const PAGE: &str = r"<!doctype html><title>HiddenPool</title><script>
const tell = what => fetch('/tell?' + encodeURIComponent(JSON.stringify(what))).catch(() => {});
tell({ language: navigator.language, zone: Intl.DateTimeFormat().resolvedOptions().timeZone });
for (const host of ['127.0.0.1', 'localhost', '[::1]', '2130706433'])
  fetch('http://' + host + ':PORT/', { mode: 'no-cors' }).catch(() => {});
let peer;
const call = () => {
  peer = new RTCPeerConnection({ iceServers: [{ urls: 'stun:stun.l.google.com:19302' }] });
  peer.createDataChannel('x');
  peer.onicecandidate = event => tell({ candidate: event.candidate?.candidate ?? 'no more' });
  peer.createOffer().then(offer => peer.setLocalDescription(offer));
};
setInterval(async () => {
  const answer = await fetch('/alive', { cache: 'no-store' }).then(it => it.text(), () => '');
  if (answer === 'call' && !peer) call();
}, 200);
</script>";

/// A server of this computer that remembers what it was asked for.
struct Server {
    address: SocketAddr,
    asked: Arc<Mutex<Vec<String>>>,
    /// The answer to a page that shows it is alive.
    word: watch::Sender<&'static str>,
}

async fn server(page: String) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&asked);
    let word = watch::Sender::new("");
    let said = word.subscribe();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (page, log, said) = (page.clone(), Arc::clone(&log), said.clone());
            tokio::spawn(async move {
                let mut request = vec![0; 8192];
                let length = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..length]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or("?").to_owned();
                let answer = if path == "/alive" {
                    (*said.borrow()).to_owned()
                } else {
                    page
                };
                log.lock().unwrap().push(path);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    answer.len()
                );
                let _ = stream.write_all((head + &answer).as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    Server {
        address,
        asked,
        word,
    }
}

impl Server {
    fn count(&self, path: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|asked| asked.starts_with(path)).count()
    }

    /// What the page has told, one value of JSON a line.
    fn told(&self) -> String {
        let asked = self.asked.lock().unwrap();
        let told = asked.iter().filter_map(|path| path.strip_prefix("/tell?"));
        told.map(|text| {
            text.replace("%22", "\"")
                .replace("%20", " ")
                .replace("%3A", ":")
                .replace("%2F", "/")
                .replace("%40", "@")
        })
        .collect::<Vec<_>>()
        .join("\n")
    }

    async fn until_alive(&self, times: usize) {
        let (wanted, since) = (self.count("/alive") + times, Instant::now());
        while self.count("/alive") < wanted {
            assert!(
                since.elapsed() < PATIENCE,
                "the page is silent: {:?}",
                self.asked.lock()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

async fn state(core: &TestCore) -> Option<SessionState> {
    let sessions = ask(core, "session_list", json!({})).await;
    let sessions: Vec<Session> = serde_json::from_value(sessions).unwrap();
    sessions.into_iter().next().map(|session| session.state)
}

fn worker(core: &TestCore) -> Process {
    let state = std::fs::read(core.dir.path().join("run/state.json"));
    let state: Value = serde_json::from_slice(&state.unwrap()).unwrap();
    let pid = state["workers"][0]["process"]["pid"].as_u64().unwrap();
    Process::open(pid.try_into().unwrap()).unwrap()
}

#[derive(Clone, Copy)]
enum Through {
    Proxy,
    Vpn,
    /// A proxy that carries no datagrams, and nobody knows whether its address stays.
    Http,
}

async fn way(core: &TestCore, outside: &Outside, through: Through) -> (Value, impl Sized) {
    let server = vpn(outside, None).await;
    let text = match through {
        Through::Proxy => {
            let address = proxy(outside, Kind::Socks5, "alice", "s3cret").await;
            format!("{address}:alice:s3cret")
        }
        Through::Vpn => server.conf(),
        Through::Http => {
            let address = proxy(outside, Kind::Http, "alice", "s3cret").await;
            format!("http://alice:s3cret@{address}")
        }
    };
    let list = json!({ "text": text });
    let route = ask(core, "route_import", list).await["lines"][0]["route_id"].take();
    (route, server)
}

/// The fingerprint of a profile after a check of it.
async fn checked(core: &TestCore, engine: &str, id: &Value) -> Value {
    let since = Instant::now();
    ask(core, "fingerprint_check", id.clone()).await;
    let shown = loop {
        let shown = ask(core, "fingerprint_get", id.clone()).await;
        if shown["checking"]["state"] != "running" {
            break shown;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    eprintln!("{engine}: checked in {:?}", since.elapsed());
    assert!(shown["checking"].is_null(), "{}", shown["checking"]);
    for finding in shown["checked"]["findings"].as_array().unwrap() {
        eprintln!("{engine}: {finding}");
    }
    shown
}

/// A page sees what the fingerprint says, drawn by chance and chosen by a person.
/// Checks the fingerprint as it was drawn and after each of the changes `by_hand`, where "most"
/// stands for all this computer lets a person choose.
async fn shows_its_fingerprint(engine: &str, by_hand: &[Value]) {
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    let (route, _server) = way(&core, &outside, Through::Proxy).await;
    let profile = json!({ "name": "Real", "engine": engine, "route_ids": [route] });
    let id = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    let id = json!({ "profile_id": id });
    for edit in std::iter::once(None).chain(by_hand.iter().map(Some)) {
        if let Some(edit) = edit {
            let mut edit = edit.clone();
            edit["profile_id"] = id["profile_id"].clone();
            let offered = ask(&core, "fingerprint_get", id.clone()).await["choices"].take();
            for (key, value) in edit.as_object_mut().unwrap() {
                if value == "most" {
                    *value = offered[key].as_array().unwrap().last().unwrap().clone();
                }
            }
            eprintln!("{engine}: {edit}");
            ask(&core, "fingerprint_update", edit).await;
        }
        let shown = checked(&core, engine, &id).await;
        let findings = shown["checked"]["findings"].as_array().unwrap();
        // Without a graphics card a browser has no WebGL. Firefox has none on a hidden desktop
        // and without a window on a Mac either.
        let may_miss = engine == "camoucat" || std::env::var_os("HIDDENPOOL_NO_CARD").is_some();
        let has_no_card = |finding: &Value| {
            may_miss && finding["aspect"] == "gpu" && finding["outcome"] == "unknown"
        };
        // The headers go on telling the scale of the monitor here, and only the engine can change that.
        // No phone has it, and no Mac with as few cores as rented computers have.
        let device = shown["identity"]["device"]["kind"].as_str();
        let is_denser = matches!(device, Some("android" | "iphone" | "mac"));
        let is_of_engine = |finding: &Value| is_denser && finding["aspect"] == "headers";
        let is_fine = |finding: &Value| {
            finding["outcome"] == "fine" || has_no_card(finding) || is_of_engine(finding)
        };
        assert!(findings.iter().all(is_fine));
    }
}

/// K1: whatever happens, a real browser goes its way or nowhere.
async fn goes_only_its_way(engine: &str, through: Through) {
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);

    let here = server(String::new()).await;
    let site = server(PAGE.replace("PORT", &here.address.port().to_string())).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    outside.names("site.test", site.address);
    outside.stun(CALLS, BERLIN.ip).await;
    let (route, _server) = way(&core, &outside, through).await;
    let pages = json!({ "pages": ["http://site.test/"] });
    let profile = json!({ "name": "Real", "engine": engine, "route_ids": [route],
        "launch": { "startup": pages } });
    let profile = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    let ids = json!({ "profile_ids": [profile] });
    ask(&core, "profile_launch", ids).await;

    let since = Instant::now();
    while site.count("/alive") == 0 {
        let state = state(&core).await;
        assert!(!matches!(state, Some(SessionState::Failed(_))), "{state:?}");
        assert!(
            since.elapsed() < PATIENCE,
            "no page: {state:?}, asked for {:?}, the site heard {:?}",
            outside.asked(),
            site.asked.lock()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    eprintln!("{engine}: the page is there after {:?}", since.elapsed());
    site.until_alive(10).await;

    // The network falls over under an open page and gets up again.
    let fallen = worker(&core);
    let before = fallen.identity().pid;
    fallen.terminate().unwrap();
    fallen.exited().await.unwrap();
    site.until_alive(10).await;
    assert_ne!(worker(&core).identity().pid, before);

    // Not before the crash: a call that loses its network process makes AliasMode 159 spin for
    // ever. It goes nowhere then, so nothing leaks, but the profile has to be opened again.
    site.word.send_replace("call");
    let since = Instant::now();
    let has_datagrams = !matches!(through, Through::Http);
    // Where nobody answers, a browser asks for as long as this and longer.
    let patience = if has_datagrams {
        PATIENCE
    } else {
        PATIENCE / 4
    };
    while !site.told().contains("no more") && since.elapsed() < patience {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let told = site.told();
    eprintln!("{engine}: {told}");
    eprintln!("{engine}: names asked for: {:?}", outside.asked());
    assert!(
        told.contains("Europe/Berlin") && told.contains(r#""language":"de"#),
        "{told}"
    );
    // AliasMode is told where its proxy comes out, Camoucat finds it only by datagrams.
    let shows_the_exit = has_datagrams || engine == "aliasmode";
    assert_eq!(
        told.contains(&format!("{} ", BERLIN.ip)),
        shows_the_exit,
        "{told}"
    );
    assert_eq!(told.contains("srflx"), shows_the_exit, "{told}");
    // As in every browser: the name that stands for the address of this computer.
    assert!(told.contains(".local "), "{told}");
    // The address this computer has in its own network; nothing is sent to find it.
    let own = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    own.connect("198.51.100.1:9").unwrap();
    let own = own.local_addr().unwrap().ip().to_string();
    assert!(!told.contains(&own), "the address of this computer is seen");
    assert_eq!(*here.asked.lock().unwrap(), Vec::<String>::new());

    let close = json!({ "profile_ids": [profile] });
    ask(&core, "profile_stop", close).await;
    let since = Instant::now();
    while state(&core).await.is_some() {
        assert!(since.elapsed() < PATIENCE, "it does not close");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The page of a site an agent has to do something on.
const FORM: &str = r#"<!doctype html><title>Shop</title><label>Name <input></label>
<button onclick="fetch('/tell?' + encodeURIComponent(document.querySelector('input').value
  + ' ' + event.isTrusted + ' ' + navigator.webdriver))">Buy</button>"#;

/// An agent opens a profile, works on a page through its proxy, and the person takes over.
async fn works_for_an_agent(engine: &str, device: &str) {
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);
    let site = server(FORM.to_owned()).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    outside.names("site.test", site.address);
    let (route, _server) = way(&core, &outside, Through::Proxy).await;
    let agent = Caller::Mcp {
        agent_id: AgentId::new(),
        name: "Claude".to_owned(),
    };
    let call = async |name: &str, params: Value| {
        let envelope = Envelope {
            request_id: RequestId::new(),
            caller: agent.clone(),
            command: Command::from_json(name, params, &agent).unwrap(),
            confirmed: true,
        };
        match core.dispatch(envelope).await {
            Ok(Reply::Done(value)) => Ok(value),
            Ok(other) => panic!("{name}: {other:?}"),
            Err(error) => Err(error),
        }
    };
    let profile = json!({ "name": "Real", "engine": engine, "route_ids": [route],
        "device": device });
    let made = call("profile_create", profile).await.unwrap();
    let id = made["profiles"][0]["id"].clone();
    let since = Instant::now();
    let launch = json!({ "profile_ids": [id], "wait_s": 60 });
    let opened = call("profile_launch", launch).await.unwrap();
    assert_eq!(opened[0]["state"], "running", "{opened}");
    eprintln!("{engine}: open for the agent after {:?}", since.elapsed());
    let look = json!({ "profile_id": id });
    // Whoever types an address into the start page goes past the proxy. That of Firefox comes a
    // little later than its tab, and on a slow computer there is an empty one beside it by then.
    let since = Instant::now();
    let start = loop {
        let mut tabs = call("tab_list", look.clone()).await.unwrap();
        let tabs = tabs.as_array_mut().unwrap();
        let is_empty = |tab: &Value| ["", "about:blank"].contains(&tab["url"].as_str().unwrap());
        if let Some(start) = tabs.iter_mut().find(|tab| !is_empty(tab)) {
            break start.take();
        }
        assert!(since.elapsed() < PATIENCE, "no start page");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    eprintln!("{engine}: {} after {:?}", start["url"], since.elapsed());
    let there = json!({ "profile_id": id, "tab_id": start["tab_id"] });
    let refused = call("page_snapshot", there).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::PageProblem);
    let go = json!({ "profile_id": id, "url": "http://site.test/" });
    call("page_navigate", go).await.unwrap();
    // Firefox gives the site another process than its start page has, and it is the same tab.
    let tabs = call("tab_list", look.clone()).await.unwrap();
    let numbers = tabs.as_array().unwrap().iter().map(|tab| &tab["tab_id"]);
    let mut numbers: Vec<_> = numbers.collect();
    numbers.dedup();
    assert_eq!(numbers.len(), tabs.as_array().unwrap().len(), "{tabs}");
    let seen = call("page_snapshot", look.clone()).await.unwrap();
    let elements = seen["elements"].as_str().unwrap().to_owned();
    let of = |words: &str| {
        let line = elements.lines().find(|line| line.contains(words)).unwrap();
        let name = line
            .split(' ')
            .find(|word| word.starts_with('e') && word[1..].parse::<u32>().is_ok());
        name.unwrap().to_owned()
    };
    let write = json!({ "profile_id": id, "ref": of("textbox"), "text": "Ada" });
    call("page_type", write).await.unwrap();
    call(
        "page_click",
        json!({ "profile_id": id, "ref": of("button") }),
    )
    .await
    .unwrap();
    let since = Instant::now();
    while !site.told().contains("Ada true false") {
        assert!(
            since.elapsed() < PATIENCE,
            "the site has heard {:?}",
            site.told()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let picture = call("page_screenshot", look.clone()).await.unwrap();
    assert!(picture["data"].as_str().unwrap().len() > 1000);

    ask(
        &core,
        "profile_take",
        json!({ "profile_id": id, "is_taken": true }),
    )
    .await;
    let refused = call("page_snapshot", look.clone()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProfileWithPerson);
    ask(
        &core,
        "profile_take",
        json!({ "profile_id": id, "is_taken": false }),
    )
    .await;
    call("page_snapshot", look).await.unwrap();

    call("profile_stop", json!({ "profile_ids": [id] }))
        .await
        .unwrap();
    let since = Instant::now();
    while state(&core).await.is_some() {
        assert!(since.elapsed() < PATIENCE, "it does not close");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    eprintln!("{engine}: closed after {:?}", since.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_works_for_an_agent() {
    works_for_an_agent("aliasmode", "this").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn a_phone_works_for_an_agent() {
    works_for_an_agent("aliasmode", "android").await;
}

/// What the very first script of a page finds.
const LOOKS: &str = r"<!doctype html><meta name=viewport content='width=device-width'><script>
fetch('/tell?' + encodeURIComponent(['looks', innerWidth <= 412, screen.orientation.type,
  navigator.maxTouchPoints, 'ontouchstart' in window, matchMedia('(pointer: coarse)').matches,
  navigator.userAgentData?.mobile ?? 'http'].join(' ')));
</script>Hello";

/// A person opens a phone. Its pages must not see the window of a computer even for a moment.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn a_phone_is_a_phone_from_the_first_moment() {
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);
    let site = server(LOOKS.to_owned()).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    outside.names("one.test", site.address);
    outside.names("two.test", site.address);
    let (route, _server) = way(&core, &outside, Through::Proxy).await;
    let pages = ["http://one.test/", "http://two.test/"];
    let profile = json!({ "name": "Phone", "engine": "aliasmode", "device": "android",
        "route_ids": [route], "launch": { "startup": { "pages": pages } } });
    let id = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    for time in 1..=2 {
        let launch = json!({ "profile_ids": [id], "wait_s": 60 });
        let opened = ask(&core, "profile_launch", launch).await;
        assert_eq!(opened[0]["state"], "running", "{opened}");
        let since = Instant::now();
        while site.told().lines().count() < 2 * time {
            assert!(since.elapsed() < PATIENCE, "{:?}", site.told());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // Agents may not touch what a person has opened for themselves.
        let look = ui_env("page_snapshot", json!({ "profile_id": id }));
        let refused = core.dispatch(look).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::ProfileNotManaged);
        ask(&core, "profile_stop", json!({ "profile_ids": [id] })).await;
        let since = Instant::now();
        while state(&core).await.is_some() {
            assert!(since.elapsed() < PATIENCE, "it does not close");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let told = site.told();
    eprintln!("{told}");
    assert_eq!(told.lines().count(), 4);
    let phone = "looks true portrait-primary 5 true true http";
    let told = told.replace("%2C", ",");
    assert!(told.lines().all(|line| line == phone), "{told}");
}

/// Tells what a page draws, by which sites find that two profiles are one person.
const DRAWS: &str = r"<!doctype html><script>
const canvas = document.createElement('canvas');
const pen = canvas.getContext('2d');
pen.fillStyle = '#f60'; pen.fillRect(10, 5, 80, 30);
pen.fillStyle = '#069'; pen.font = '16px Arial'; pen.fillText('Cwm fjordbank', 4, 40);
const code = new TextEncoder().encode(canvas.toDataURL());
let sum = 7;
for (const byte of code) sum = (sum * 31 + byte) >>> 0;
fetch('/tell?' + ['draws', sum].join('%20'));
</script>Hello";

/// A screen that is not the one of this computer and fits its monitor.
#[cfg(target_os = "macos")]
const SCREEN: (u32, u32) = (1440, 900);
#[cfg(not(target_os = "macos"))]
const SCREEN: (u32, u32) = (1920, 1080);

/// Opens a profile `times` times and tells what its page has drawn at each of them.
async fn drawn(engine: &str, device: &str, is_fresh: bool, times: usize) -> Vec<String> {
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);
    let site = server(DRAWS.to_owned()).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    outside.names("one.test", site.address);
    let (route, _server) = way(&core, &outside, Through::Proxy).await;
    let launch = json!({ "startup": { "pages": ["http://one.test/"] },
        "new_fingerprint": is_fresh });
    let profile = json!({ "name": "Draws", "engine": engine, "device": device,
        "route_ids": [route], "launch": launch });
    let id = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    for time in 1..=times {
        let launch = json!({ "profile_ids": [id], "wait_s": 90 });
        let opened = ask(&core, "profile_launch", launch).await;
        assert_eq!(opened[0]["state"], "running", "{opened}");
        let since = Instant::now();
        while site.told().lines().count() < time {
            assert!(since.elapsed() < PATIENCE, "{:?}", site.told());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        ask(&core, "profile_stop", json!({ "profile_ids": [id] })).await;
        let since = Instant::now();
        while state(&core).await.is_some() {
            assert!(since.elapsed() < PATIENCE, "it does not close");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let told = site.told();
    eprintln!("{engine} {device}, new each time: {is_fresh}: {told:?}");
    told.lines().map(str::to_owned).collect()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_draws_as_the_fingerprint_says() {
    for device in ["this", "windows", "mac", "android"] {
        let fresh = drawn("aliasmode", device, true, 2).await;
        assert_ne!(fresh[0], fresh[1], "{device}");
        let steady = drawn("aliasmode", device, false, 2).await;
        assert_eq!(steady[0], steady[1], "{device}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_draws_differently_at_every_start() {
    // As any Firefox does by itself.
    let drawn = drawn("camoucat", "windows", false, 2).await;
    assert_ne!(drawn[0], drawn[1]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_works_for_an_agent() {
    works_for_an_agent("camoucat", "this").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_goes_only_through_its_proxy() {
    goes_only_its_way("aliasmode", Through::Proxy).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_goes_only_through_its_vpn() {
    goes_only_its_way("aliasmode", Through::Vpn).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_tells_a_call_where_its_proxy_comes_out() {
    goes_only_its_way("aliasmode", Through::Http).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_goes_only_through_its_proxy() {
    goes_only_its_way("camoucat", Through::Proxy).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_goes_only_through_its_vpn() {
    goes_only_its_way("camoucat", Through::Vpn).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_tells_no_address_a_call_cannot_find() {
    goes_only_its_way("camoucat", Through::Http).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_shows_its_fingerprint() {
    // On a Mac it cannot name another place.
    let place = if cfg!(target_os = "macos") {
        "blocked"
    } else {
        "exit"
    };
    let by_hand = json!({ "cores": "most", "memory": "most", "language": "fr-FR",
        "time_zone": "Europe/Paris", "geolocation": place, "webrtc": "connections",
        "screen": { "width": SCREEN.0, "height": SCREEN.1 } });
    shows_its_fingerprint("aliasmode", &[by_hand]).await;
}

/// The machine of such a profile comes from its seed, and this one draws a laptop at 125 % on Windows.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn a_profile_of_0_2_2_has_the_scale_of_the_monitor() {
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    let (route, _server) = way(&core, &outside, Through::Proxy).await;
    let profile = json!({ "name": "Real", "engine": "aliasmode", "route_ids": [route] });
    let id = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    let profile = serde_json::from_value(id.clone()).unwrap();
    let identities = core.store.identities();
    let (mut old, _) = identities.get(profile).await.unwrap();
    old.machine = Machine::ALIASMODE;
    old.seed = serde_json::from_value(json!("2d63d80ec872a160e1b02eb68edf0b21")).unwrap();
    let stored = identities.replace(profile, old, ReplaceReason::Edit).await;
    stored.unwrap();
    // Sites know it. One they do not know shows this computer.
    let opened = core.store.profiles().note_session(profile, true).await;
    opened.unwrap();
    let shown = checked(&core, "aliasmode", &json!({ "profile_id": id })).await;
    let findings = shown["checked"]["findings"].as_array().unwrap();
    let scale = findings
        .iter()
        .filter(|finding| finding["aspect"] == "density" || finding["aspect"] == "headers");
    let outcomes: Vec<&Value> = scale.map(|finding| &finding["outcome"]).collect();
    assert_eq!(outcomes, ["fine", "fine"]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_passes_for_other_devices() {
    // Its build for a Mac refuses every site that asks.
    let place = if cfg!(target_os = "macos") {
        json!("blocked")
    } else {
        json!({ "at": { "latitude": 48_856_600, "longitude": 2_352_200 } })
    };
    let own_words = "Mozilla/5.0 (Linux; Android 15; SM-S911B) AppleWebKit/537.36 (KHTML, like \
                     Gecko) Chrome/140.0.0.0 Mobile Safari/537.36";
    let devices = [
        json!({ "device": "windows" }),
        json!({ "cores": "most", "memory": "most" }),
        json!({ "device": "mac" }),
        json!({ "device": "linux" }),
        json!({ "device": "iphone" }),
        json!({ "device": "android" }),
        json!({ "model": "SM-S911B", "system": "15", "user_agent": own_words,
            "geolocation": place }),
        json!({ "device": "this", "noise": true }),
    ];
    shows_its_fingerprint("aliasmode", &devices).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_shows_its_fingerprint() {
    let by_hand = json!({ "cores": "most", "language": "fr-FR", "time_zone": "Europe/Paris",
        "geolocation": "exit", "webrtc": "off",
        "screen": { "width": SCREEN.0, "height": SCREEN.1 } });
    shows_its_fingerprint("camoucat", &[by_hand]).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_passes_for_other_devices() {
    let devices = ["windows", "mac", "linux"].map(|device| json!({ "device": device }));
    shows_its_fingerprint("camoucat", &devices).await;
}

/// What the counter keeps besides the count, wherever it can.
const VAULT: &str = "the vault of the counter";

/// An extension that counts in its own storage how often it has met the page.
fn counter(folder: &Path, engine: &str, version: &str) {
    let mut manifest = json!({ "name": "Counter", "version": version, "permissions": ["storage"],
        "content_scripts": [{ "matches": ["http://site.test/*"], "js": ["count.js"] }] });
    if engine == "camoucat" {
        manifest["manifest_version"] = json!(2);
        manifest["browser_specific_settings"] = json!({ "gecko": { "id": "counter@test" } });
        manifest["background"] = json!({ "scripts": ["keep.js"] });
    } else {
        manifest["manifest_version"] = json!(3);
        manifest["background"] = json!({ "service_worker": "keep.js" });
    }
    let script = "(async () => { document.documentElement.dataset.met = '';
        const { storage, runtime } = globalThis.browser ?? chrome;
        const { met = 0 } = await storage.local.get('met');
        await storage.local.set({ met: met + 1, vault: VAULT });
        await storage.sync.set({ vault: VAULT });
        while (!await runtime.sendMessage('keep').catch(() => {}))
            await new Promise(done => setTimeout(done, 50));
        const told = { met: met + 1, version: runtime.getManifest().version, id: runtime.id };
        fetch(location.origin + '/tell?' + encodeURIComponent(JSON.stringify(told))); })()";
    let keep = "chrome.runtime.onMessage.addListener((_, from, answer) => {
        const vault = indexedDB.open('vault');
        vault.onupgradeneeded = () => vault.result.createObjectStore('all').put(VAULT, 1);
        vault.onsuccess = () => answer('kept');
        return true; })";
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join("manifest.json"), manifest.to_string()).unwrap();
    // The scripts are no vault, though browsers keep copies of them.
    let vault = format!("{:?}.join(' ')", VAULT.split(' ').collect::<Vec<_>>());
    for (name, script) in [("count.js", script), ("keep.js", keep)] {
        std::fs::write(folder.join(name), script.replace("VAULT", &vault)).unwrap();
    }
}

/// The files below the `folder` with the vault in them.
fn vaults(folder: &Path) -> Vec<PathBuf> {
    let (mut found, mut rest) = (Vec::new(), vec![folder.to_path_buf()]);
    while let Some(folder) = rest.pop() {
        let entries = std::fs::read_dir(folder).unwrap();
        for path in entries.map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                rest.push(path);
            } else {
                // A lock of a browser is a link that leads nowhere.
                let content = std::fs::read(&path).unwrap_or_default();
                let mut parts = content.windows(VAULT.len());
                found.extend(parts.any(|part| part == VAULT.as_bytes()).then_some(path));
            }
        }
    }
    found
}

/// The data of an extension outlive the browser and a new version, stay out of a file without
/// extensions, and go when it is deleted.
async fn keeps_an_extension(engine: &str) {
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);
    // Without windows Chromium may open its first page before the extensions are there.
    let page = "<!doctype html><title>Site</title><script>
        setTimeout(() => 'met' in document.documentElement.dataset || location.reload(), 1000);
    </script>";
    let site = server(page.to_owned()).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    outside.names("site.test", site.address);
    let (route, _server) = way(&core, &outside, Through::Proxy).await;
    let work = core.dir.path().join("work");
    counter(&work, engine, "1.0");
    let added = ask(&core, "extension_add", json!({ "source": work })).await;
    let pages = json!({ "pages": ["http://site.test/"] });
    let profile = json!({ "name": "Real", "engine": engine, "route_ids": [route],
        "extensions": { "added": [added["id"]] }, "launch": { "startup": pages } });
    let profile = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    let ids = json!({ "profile_ids": [profile] });
    for (met, version) in [(1, "1.0"), (2, "1.0"), (3, "2.0")] {
        if version == "2.0" {
            counter(&work, engine, version);
            // The key of the library makes it the same extension.
            let folder = core.dir.path().join("again");
            let _ = std::fs::remove_dir_all(&folder);
            newer(&core, &work, &folder, engine).await;
        }
        ask(&core, "profile_launch", ids.clone()).await;
        let since = Instant::now();
        let wanted = format!("\"met\":{met}");
        while !site.told().contains(&wanted) {
            let state = state(&core).await;
            assert!(!matches!(state, Some(SessionState::Failed(_))), "{state:?}");
            assert!(since.elapsed() < PATIENCE, "{state:?} {}", site.told());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let told = site.told();
        let told = told.lines().last().unwrap();
        eprintln!("{engine}: {told} after {:?}", since.elapsed());
        assert!(told.contains(version), "{told}");
        assert!(
            told.contains(added["browser_id"].as_str().unwrap()),
            "{told}"
        );
        close(&core, &ids).await;
    }

    let folder = |core: &TestCore| {
        let profiles = core.dir.path().join("profiles");
        profiles.join(profile.as_str().unwrap()).join("browser")
    };
    let kept = vaults(&folder(&core));
    assert!(kept.len() > 2, "{kept:?}");
    let (file, there) = (core.dir.path().join("real.hiddenpool"), test_core().await);
    let mut moves = json!({ "profile_ids": [profile], "path": file,
        "password": "seven quiet lamps under water", "without": ["extensions"] });
    run(&core, "profile_export", moves.clone()).await;
    moves["without"] = json!([]);
    run(&there, "profile_import", moves).await;
    assert_eq!(vaults(&folder(&there)), [] as [PathBuf; 0], "{engine}");

    let deleted = json!({ "extension_ids": [added["id"]] });
    ask(&core, "extension_delete", deleted).await;
    // The page loads again and again until it meets the extension.
    let visits = site.count("/") + 5;
    ask(&core, "profile_launch", ids.clone()).await;
    let since = Instant::now();
    while site.count("/") < visits {
        assert!(since.elapsed() < PATIENCE, "{:?}", state(&core).await);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    close(&core, &ids).await;
    assert_eq!(vaults(&folder(&core)), [] as [PathBuf; 0], "{engine}");
}

async fn close(core: &TestCore, ids: &Value) {
    ask(core, "profile_stop", ids.clone()).await;
    while state(core).await.is_some() {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// What a site keeps survives the way through the archive, and nothing lies open in between.
async fn keeps_its_data_under_a_password(engine: &str) {
    if engine == "camoucat" {
        // Nothing else asks it politely to close.
        needs_windows();
    }
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);
    let page = "<!doctype html><title>Site</title><script>
        const met = Number(localStorage.met || 0) + 1;
        localStorage.met = met;
        const told = JSON.stringify({ met, cookie: document.cookie });
        document.cookie = 'kept=yes; max-age=86400';
        fetch('/tell?' + encodeURIComponent(told));
    </script>";
    let site = server(page.to_owned()).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    outside.names("site.test", site.address);
    let (route, _server) = way(&core, &outside, Through::Proxy).await;
    let pages = json!({ "pages": ["http://site.test/"] });
    let profile = json!({ "name": "Real", "engine": engine, "route_ids": [route],
        "launch": { "startup": pages } });
    let profile = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    let ids = json!({ "profile_ids": [profile] });
    let profiles = core.dir.path().join("profiles");
    let folder = profiles.join(profile.as_str().unwrap());
    let closed = || async {
        while let Some(now) = state(&core).await {
            assert!(!matches!(now, SessionState::Failed(_)), "{now:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let seal = json!({ "profile_ids": [profile], "password": "seven quiet lamps under water" });
    ask(&core, "profile_seal", seal).await;
    closed().await;
    for met in 1..=3 {
        ask(&core, "profile_launch", ids.clone()).await;
        let since = Instant::now();
        let wanted = format!("\"met\":{met}");
        while !site.told().contains(&wanted) {
            let state = state(&core).await;
            assert!(!matches!(state, Some(SessionState::Failed(_))), "{state:?}");
            assert!(since.elapsed() < PATIENCE, "{state:?} {}", site.told());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let told = site.told();
        let told = told.lines().last().unwrap().to_owned();
        eprintln!("{engine}: {told} after {:?}", since.elapsed());
        assert_eq!(told.contains("kept%3Dyes"), met > 1, "{told}");
        // The browser writes its cookies down once in a while.
        tokio::time::sleep(Duration::from_secs(2)).await;
        let since = Instant::now();
        ask(&core, "profile_stop", ids.clone()).await;
        closed().await;
        let archive = std::fs::read_dir(format!("{}.sealed", folder.display()));
        let sizes = archive
            .unwrap()
            .flatten()
            .map(|file| file.metadata().unwrap().len());
        eprintln!(
            "{engine}: sealed after {:?}, {:?} bytes",
            since.elapsed(),
            sizes.collect::<Vec<_>>()
        );
        assert!(!folder.exists());
    }
}

/// On a Mac a program goes on without windows, and its person thinks it is closed.
async fn closes_with_its_last_window(engine: &str) {
    needs_windows();
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);
    let page = "<!doctype html><title>Site</title><script>
        setInterval(async () => {
            const answer = await fetch('/alive', { cache: 'no-store' }).then(it => it.text());
            if (answer === 'close') window.close();
        }, 200);
    </script>";
    let site = server(page.to_owned()).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    outside.names("site.test", site.address);
    let (route, _server) = way(&core, &outside, Through::Proxy).await;
    let profile = json!({ "name": "Real", "engine": engine, "route_ids": [route],
        "launch": { "startup": { "pages": ["http://site.test/"] } } });
    let profile = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    let launch = json!({ "profile_ids": [profile], "wait_s": 60 });
    let opened = ask(&core, "profile_launch", launch).await;
    assert_eq!(opened[0]["state"], "running", "{opened}");
    // It stays open as long as its window does.
    site.until_alive(25).await;
    assert!(matches!(
        state(&core).await,
        Some(SessionState::Running { .. })
    ));
    site.word.send_replace("close");
    let since = Instant::now();
    while let Some(now) = state(&core).await {
        assert!(!matches!(now, SessionState::Failed(_)), "{now:?}");
        assert!(since.elapsed() < PATIENCE, "it goes on: {now:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    eprintln!(
        "{engine}: closed {:?} after its last window",
        since.elapsed()
    );
    #[cfg(target_os = "macos")]
    {
        let folder = core.dir.path().join("profiles");
        let folder = folder.join(profile.as_str().unwrap()).canonicalize();
        let apart = hp_platform::paths::caches_apart(&folder.unwrap()).unwrap();
        assert!(!apart.exists(), "caches lie outside the profile");
    }
}

/// A profile has two windows when it is closed.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_comes_back_with_all_its_windows() {
    needs_windows();
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);
    let page = "<!doctype html><title>Shop</title><a href='/two'>Two</a><script>
        fetch('/seen' + location.pathname, { cache: 'no-store' });
    </script>";
    let site = server(page.to_owned()).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    outside.names("site.test", site.address);
    let (route, _server) = way(&core, &outside, Through::Proxy).await;
    let profile = json!({ "name": "Real", "engine": "aliasmode", "route_ids": [route],
        "launch": { "startup": "restore_last" } });
    let id = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    let agent = Caller::Mcp {
        agent_id: AgentId::new(),
        name: "Agent".to_owned(),
    };
    let call = async |name: &str, params: Value| match core
        .dispatch(env_for(agent.clone(), name, params))
        .await
    {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    };
    let until_seen = async |times: usize| {
        let since = Instant::now();
        while ["/seen/one", "/seen/two"].map(|page| site.count(page)) != [times; 2] {
            assert!(since.elapsed() < PATIENCE, "{:?}", site.asked.lock());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let launch = json!({ "profile_ids": [id], "wait_s": 60 });
    call("profile_launch", launch.clone()).await;
    let go = json!({ "profile_id": id, "url": "http://site.test/one" });
    call("page_navigate", go).await;
    let seen = call("page_snapshot", json!({ "profile_id": id })).await;
    let elements = seen["elements"].as_str().unwrap();
    let link = elements.lines().find(|line| line.contains("link")).unwrap();
    let is_name = |word: &&str| word.starts_with('e') && word[1..].parse::<u32>().is_ok();
    let link = link.split(' ').find(is_name).unwrap();
    // As a person does it to get a new window.
    let click = json!({ "profile_id": id, "ref": link, "modifiers": ["Shift"] });
    call("page_click", click).await;
    until_seen(1).await;
    ask(&core, "profile_stop", json!({ "profile_ids": [id] })).await;
    let since = Instant::now();
    while state(&core).await.is_some() {
        assert!(since.elapsed() < PATIENCE, "it does not close");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    call("profile_launch", launch).await;
    until_seen(2).await;
}

/// Some things are only seen with a window.
fn needs_windows() {
    let is_unseen = cfg!(target_os = "macos") && std::env::var_os("HIDDENPOOL_HEADLESS").is_some();
    assert!(!is_unseen, "run it without HIDDENPOOL_HEADLESS");
}

/// Cookies are put into a closed profile, the site writes something down, the profile moves to
/// another computer in a file, and the site there sees whom it knows.
async fn moves_with_its_cookies(engine: &str) {
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let page = "<!doctype html><title>Site</title><script>
        const met = Number(localStorage.met || 0) + 1;
        localStorage.met = met;
        fetch('/tell?' + encodeURIComponent(JSON.stringify({ met, cookie: document.cookie })));
    </script>";
    let site = server(page.to_owned()).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    outside.names("site.test", site.address);
    let old = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(old.dir.path(), &[BERLIN]);
    let (route, _server) = way(&old, &outside, Through::Proxy).await;
    let pages = json!({ "pages": ["http://site.test/"] });
    let profile = json!({ "name": "Real", "engine": engine, "route_ids": [route],
        "launch": { "startup": pages } });
    let profile = ask(&old, "profile_create", profile).await["profiles"][0]["id"].take();
    let cookies = json!([
        { "name": "signed", "value": "in", "domain": "site.test", "session": true },
        { "name": "below", "value": "too", "domain": ".site.test", "expirationDate": 2_000_000_000 },
    ]);
    let since = Instant::now();
    let import = json!({ "profile_id": profile, "text": cookies.to_string() });
    let put = ask(&old, "cookie_import", import).await;
    eprintln!("{engine}: {put} after {:?}", since.elapsed());
    assert_eq!(put, json!({ "count": 2, "skipped": 0 }));
    assert_eq!(site.count("/"), 0, "a site has been visited");
    let export = ask(&old, "cookie_export", json!({ "profile_id": profile })).await;
    assert_eq!(export["count"], 2, "{export}");
    change_one_site(&old, &profile, engine == "aliasmode").await;

    let visit = async |core: &TestCore, met: usize| {
        let ids = json!({ "profile_ids": [profile] });
        ask(core, "profile_launch", ids.clone()).await;
        let since = Instant::now();
        while !site.told().contains(&format!("\"met\":{met}")) {
            let state = state(core).await;
            assert!(!matches!(state, Some(SessionState::Failed(_))), "{state:?}");
            assert!(since.elapsed() < PATIENCE, "{state:?} {}", site.told());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let told = site.told();
        let told = told.lines().last().unwrap();
        eprintln!("{engine}: {told} after {:?}", since.elapsed());
        assert!(
            told.contains("signed%3Din") && told.contains("below%3Dtoo"),
            "{told}"
        );
        // The browser writes such things down once in a while.
        tokio::time::sleep(Duration::from_secs(6)).await;
        close(core, &ids).await;
    };
    visit(&old, 1).await;

    let file = old.dir.path().join("real.hiddenpool");
    let password = "seven quiet lamps under water";
    let export = json!({ "profile_ids": [profile], "path": file, "password": password });
    let since = Instant::now();
    let made = run(&old, "profile_export", export).await;
    eprintln!("{engine}: {made} after {:?}", since.elapsed());
    let new = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(new.dir.path(), &[BERLIN]);
    let import = json!({ "profile_ids": [profile], "path": file, "password": password });
    run(&new, "profile_import", import).await;
    visit(&new, 2).await;
}

/// Whoever clears the cookies of one site leaves the others as they are. `has_partitions`: the
/// browser tells which cookies of a frame belong to which page.
async fn change_one_site(core: &TestCore, profile: &Value, has_partitions: bool) {
    let chat = |value: &str, page: Option<&str>| {
        json!({ "name": "chat", "value": value, "domain": "chat.test", "secure": true,
            "sameSite": "no_restriction", "expirationDate": 2_000_000_000,
            "partitionKey": page.map(|page| json!({ "topLevelSite": page,
                "hasCrossSiteAncestor": true })) })
    };
    let other = json!({ "name": "other", "value": "1", "domain": "other.test", "httpOnly": true });
    let cookies = json!([
        chat("own", None),
        chat("a", Some("https://a.test")),
        chat("b", Some("https://b.test")),
        other,
    ]);
    let import = json!({ "profile_id": profile, "text": cookies.to_string() });
    let put = ask(core, "cookie_import", import).await;
    let count = if has_partitions { 4 } else { 2 };
    assert_eq!(put, json!({ "count": count, "skipped": 4 - count }));
    let clear = json!({ "profile_id": profile, "sites": ["other.test"] });
    let cleared = ask(core, "cookie_clear", clear).await;
    assert_eq!(cleared, json!({ "count": 1 }));
    let export = ask(core, "cookie_export", json!({ "profile_id": profile })).await;
    let left: Vec<Value> = serde_json::from_str(export["text"].as_str().unwrap()).unwrap();
    let told = left.iter().map(|cookie| {
        let page = cookie["partitionKey"]["topLevelSite"].as_str();
        let words = [cookie["name"].as_str(), cookie["value"].as_str(), page];
        words
            .map(|word| word.unwrap_or_default().to_owned())
            .join(" ")
    });
    let mut told: Vec<_> = told.collect();
    told.sort();
    let mut wanted = vec!["below too ", "chat own ", "signed in "];
    if has_partitions {
        wanted.extend(["chat a https://a.test", "chat b https://b.test"]);
        wanted.sort_unstable();
    }
    assert_eq!(told, wanted);
}

/// Waits for the end of a long command.
async fn run(core: &TestCore, name: &str, params: Value) -> Value {
    let Ok(Reply::Started(started)) = core.dispatch(ui_env(name, params)).await else {
        panic!("{name} does not start")
    };
    match core.wait(started.op_id, PATIENCE).await {
        Ok(OperationOutcome::Succeeded(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_moves_with_its_cookies() {
    moves_with_its_cookies("aliasmode").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_moves_with_its_cookies() {
    moves_with_its_cookies("camoucat").await;
}

/// An extension of the second manifest stops what a page asks for, and its button counts.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_lets_an_old_extension_stop_requests() {
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);
    let page = "<!doctype html><title>Site</title><script>
        const ask = () => fetch('/ad').then(() => setTimeout(ask, 300), () => fetch('/tell?stopped'));
        ask();
    </script>";
    let site = server(page.to_owned()).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    outside.names("site.test", site.address);
    let (route, _server) = way(&core, &outside, Through::Proxy).await;

    let work = core.dir.path().join("work");
    let manifest = json!({ "manifest_version": 2, "name": "Blocker", "version": "1.0",
        "minimum_chrome_version": "120", "browser_action": { "default_title": "Blocker" },
        "background": { "scripts": ["block.js"] },
        "permissions": ["webRequest", "webRequestBlocking", "http://site.test/*"] });
    let script = "let count = 0;
        const { browserAction: button, webRequest } = chrome;
        webRequest.onBeforeRequest.addListener(() => {
            button.setBadgeText({ text: String(++count) }, () => {
                button.getBadgeText({}, text => fetch('http://site.test/tell?badge-' + text));
            });
            return { cancel: true };
        }, { urls: ['http://site.test/ad'] }, ['blocking']);";
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(work.join("block.js"), script).unwrap();
    let added = ask(&core, "extension_add", json!({ "source": work })).await;
    assert_eq!(added["family"], "chromium");

    let pages = json!({ "pages": ["http://site.test/"] });
    let profile = json!({ "name": "Real", "engine": "aliasmode", "route_ids": [route],
        "extensions": { "added": [added["id"]] }, "launch": { "startup": pages } });
    let profile = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    let ids = json!({ "profile_ids": [profile] });
    ask(&core, "profile_launch", ids.clone()).await;
    let since = Instant::now();
    while !["stopped", "badge-1"]
        .iter()
        .all(|word| site.told().contains(word))
    {
        let state = state(&core).await;
        assert!(!matches!(state, Some(SessionState::Failed(_))), "{state:?}");
        assert!(since.elapsed() < PATIENCE, "{state:?} {}", site.told());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    eprintln!(
        "an old extension stops requests after {:?}",
        since.elapsed()
    );
    ask(&core, "profile_stop", ids).await;
}

/// Puts the new files into the library as the next version of the extension that is there.
async fn newer(core: &TestCore, work: &Path, folder: &Path, engine: &str) {
    std::fs::create_dir_all(folder).unwrap();
    for name in ["count.js", "keep.js"] {
        std::fs::copy(work.join(name), folder.join(name)).unwrap();
    }
    let manifest = std::fs::read(work.join("manifest.json")).unwrap();
    let mut manifest: Value = serde_json::from_slice(&manifest).unwrap();
    if engine == "aliasmode" {
        let library = std::fs::read_dir(core.dir.path().join("extensions")).unwrap();
        let known = library.flatten().next().unwrap().path();
        let known = std::fs::read(known.join("files").join("manifest.json")).unwrap();
        let known: Value = serde_json::from_slice(&known).unwrap();
        manifest["key"] = known["key"].clone();
    }
    std::fs::write(folder.join("manifest.json"), manifest.to_string()).unwrap();
    let added = ask(core, "extension_add", json!({ "source": folder })).await;
    assert_eq!(added["version"], "2.0");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_keeps_an_extension() {
    keeps_an_extension("aliasmode").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_keeps_an_extension() {
    keeps_an_extension("camoucat").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_keeps_its_data_under_a_password() {
    keeps_its_data_under_a_password("aliasmode").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_keeps_its_data_under_a_password() {
    keeps_its_data_under_a_password("camoucat").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_closes_with_its_last_window() {
    closes_with_its_last_window("aliasmode").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_closes_with_its_last_window() {
    closes_with_its_last_window("camoucat").await;
}

/// The files in the folder whose names or contents have the text in them, as programs write it or
/// as Windows does.
fn files_with(text: &str, folder: &Path) -> Vec<PathBuf> {
    let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let has = |bytes: &[u8]| {
        let has = |text: &[u8]| bytes.windows(text.len()).any(|part| part == text);
        has(text.as_bytes()) || has(&wide)
    };
    let (mut found, mut folders) = (Vec::new(), vec![folder.to_path_buf()]);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().contains(text) {
                found.push(path);
            } else if path.is_dir() {
                folders.push(path);
            } else if std::fs::read(&path).is_ok_and(|bytes| has(&bytes)) {
                found.push(path);
            }
        }
    }
    found
}

/// What tells of the text outside of the `folder`: beside it, among the temporary files, and where
/// Windows keeps what somebody has opened lately and what programs have told them.
fn traces_of(text: &str, folder: &Path) -> Vec<PathBuf> {
    let of_windows = [
        ("APPDATA", r"Microsoft\Windows\Recent"),
        ("LOCALAPPDATA", r"Microsoft\Windows\Notifications"),
    ];
    let of_windows = of_windows
        .into_iter()
        .filter_map(|(data, place)| Some(PathBuf::from(std::env::var_os(data)?).join(place)));
    let places = std::iter::once(std::env::temp_dir()).chain(of_windows);
    let found = places.flat_map(|place| files_with(text, &place));
    found.filter(|file| !file.starts_with(folder)).collect()
}

/// An extension that shows the title of a page as a notification of the system. The page hears of it.
fn crier(folder: &Path, engine: &str) {
    let mut manifest = json!({ "name": "Crier", "version": "1.0", "permissions": ["notifications"],
        "content_scripts": [{ "matches": ["http://*/*"], "js": ["ask.js"] }] });
    if engine == "camoucat" {
        manifest["manifest_version"] = json!(2);
        manifest["browser_specific_settings"] = json!({ "gecko": { "id": "crier@test" } });
        manifest["background"] = json!({ "scripts": ["cry.js"] });
    } else {
        manifest["manifest_version"] = json!(3);
        manifest["background"] = json!({ "service_worker": "cry.js" });
    }
    let ask = "(async () => {
        if (location.host === 'site.test') return;
        while (!await chrome.runtime.sendMessage(document.title).catch(() => {}))
            await new Promise(done => setTimeout(done, 50));
        fetch(location.origin + '/told');
    })()";
    let cry = "const iconUrl = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
        chrome.runtime.onMessage.addListener((title, _, answer) => {
            const shown = { type: 'basic', iconUrl, title, message: title };
            chrome.notifications.create(shown, () => answer(!chrome.runtime.lastError));
            return true;
        })";
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join("manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(folder.join("ask.js"), ask).unwrap();
    std::fs::write(folder.join("cry.js"), cry).unwrap();
}

/// A disposable profile has cookies, a history, extensions and what somebody has downloaded for as
/// long as it is open. They are only in its folder, which is in memory, and gone when it closes.
async fn leaves_nothing_on_the_disk(engine: &str) {
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);
    // Nothing else is called so. The profile itself knows only of the first site.
    let mark = format!("quokka-{engine}");
    let page = "<!doctype html><title>MARK</title><script>
        if (location.host !== 'MARK.test') location.href = 'http://MARK.test/';
        else {
            document.cookie = 'kept=MARK; max-age=86400';
            localStorage.setItem('kept', 'MARK');
            const link = document.createElement('a');
            [link.href, link.download] = ['/file', 'MARK.txt'];
            document.documentElement.append(link);
            link.click();
        }
    </script>";
    let site = server(page.replace("MARK", &mark)).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    for name in ["site.test", &format!("{mark}.test")] {
        outside.names(name, site.address);
    }
    let (route, _server) = way(&core, &outside, Through::Proxy).await;
    let work = core.dir.path().join("work");
    crier(&work, engine);
    let added = ask(&core, "extension_add", json!({ "source": work })).await;
    let profile = json!({ "name": "Real", "engine": engine, "route_ids": [route],
        "kind": "disposable", "extensions": { "added": [added["id"]] },
        "launch": { "startup": { "pages": ["http://site.test/"] } } });
    let profile = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    let folder = core.dir.path().join("profiles");
    let folder = folder.join(profile.as_str().unwrap());
    let ids = json!({ "profile_ids": [profile] });
    let is_open = async || matches!(state(&core).await, Some(SessionState::Running { .. }));
    for round in 1..=2 {
        let since = Instant::now();
        ask(&core, "profile_launch", ids.clone()).await;
        while !is_open().await {
            let state = state(&core).await;
            assert!(!matches!(state, Some(SessionState::Failed(_))), "{state:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        eprintln!("{engine}: open after {:?}", since.elapsed());
        #[cfg(windows)]
        assert!(hp_platform::memory::Keeper::over(&folder).await.is_some());
        let download = folder.join("downloads").join(format!("{mark}.txt"));
        while !download.exists() || site.count("/told") < round {
            assert!(
                since.elapsed() < PATIENCE,
                "downloaded: {}",
                download.exists()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // The browser writes its cookies down once in a while, and lets nobody look at them.
        tokio::time::sleep(Duration::from_secs(35)).await;
        let written = files_with(&mark, &folder);
        assert!(written.len() > 1, "{written:?}");
        let outside = traces_of(&mark, &folder);
        assert!(outside.is_empty(), "{outside:?}");

        // It closes because somebody wants it to, and not because its files have gone.
        assert!(is_open().await, "{:?}", state(&core).await);
        let since = Instant::now();
        ask(&core, "profile_stop", ids.clone()).await;
        while let Some(now) = state(&core).await {
            assert!(!matches!(now, SessionState::Failed(_)), "{now:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        eprintln!("{engine}: gone after {:?}", since.elapsed());
        assert!(!folder.exists());
        let left = traces_of(&mark, &folder);
        assert!(left.is_empty(), "{left:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_leaves_nothing_on_the_disk() {
    leaves_nothing_on_the_disk("aliasmode").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_leaves_nothing_on_the_disk() {
    leaves_nothing_on_the_disk("camoucat").await;
}

/// The person finds each of two open profiles in the taskbar or in the Dock.
async fn has_its_own_icon(engine: &str) {
    needs_windows();
    let browsers = std::env::var("HIDDENPOOL_BROWSERS").unwrap();
    let core = core_with_real_browsers(Path::new(&browsers)).await;
    put_base(core.dir.path(), &[BERLIN]);
    let page = "<!doctype html><title>Shop</title>
        <button onclick=\"open('/two', '', 'width=500,height=400')\">More</button>";
    let site = server(page.to_owned()).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    outside.names("site.test", site.address);
    let (route, _server) = way(&core, &outside, Through::Proxy).await;
    let pages = json!({ "startup": { "pages": ["http://site.test/one"] } });
    let profiles = json!({ "name": "Shop", "count": 2, "engine": engine, "route_ids": [route],
        "launch": pages, "launch_mode": "managed" });
    let profiles = ask(&core, "profile_create", profiles).await["profiles"].take();
    let ids = json!([profiles[0]["id"], profiles[1]["id"]]);
    let launch = json!({ "profile_ids": ids, "wait_s": 60 });
    let opened = ask(&core, "profile_launch", launch).await;
    assert_eq!(opened[1]["state"], "running", "{opened}");
    let since = Instant::now();
    while site.count("/one") < 2 {
        assert!(since.elapsed() < PATIENCE, "{:?}", site.asked.lock());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    #[cfg(target_os = "macos")]
    are_in_the_dock(&core, &ids, Path::new(&browsers)).await;
    #[cfg(windows)]
    are_in_the_taskbar(&core, &ids, Path::new(&browsers)).await;
}

/// Under the names of the profiles, from copies that are gone with them.
#[cfg(target_os = "macos")]
async fn are_in_the_dock(core: &TestCore, ids: &Value, browsers: &Path) {
    let folder = browsers.join(hp_core::OPEN);
    let running = hp_platform::process::running_from(&folder);
    let running: Vec<_> = running.map(|one| one.pid).collect();
    let mut names = hp_platform::test_support::names_of(&running);
    names.sort();
    assert_eq!(names, ["Shop 1", "Shop 2"]);
    ask(core, "profile_stop", json!({ "profile_ids": ids })).await;
    let since = Instant::now();
    while std::fs::read_dir(&folder).unwrap().next().is_some() {
        assert!(since.elapsed() < PATIENCE, "a copy stays");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Each under a button of its own with its picture, and the windows its pages open are there too.
#[cfg(windows)]
async fn are_in_the_taskbar(core: &TestCore, ids: &Value, browsers: &Path) {
    use hp_platform::test_support::{Worn, worn_by};

    let folder = browsers.join(hp_core::ENGINES);
    let numbers_of = |worn: &[Worn]| -> Vec<_> {
        let drawn = worn.iter().filter(|worn| worn.icon != 0);
        drawn.filter_map(|worn| worn.number).collect()
    };
    let until = async |is_so: &dyn Fn(&[Worn]) -> bool| {
        let since = Instant::now();
        loop {
            let running = hp_platform::process::running_from(&folder);
            let worn = worn_by(&running.map(|one| one.pid).collect::<Vec<_>>());
            if is_so(&worn) {
                return worn;
            }
            assert!(since.elapsed() < PATIENCE, "{worn:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let two = until(&|worn| numbers_of(worn) == [1, 2]).await;
    let picture = json!({ "picture": { "shape": "star", "color": "plum" } });
    let edit = json!({ "profile_id": ids[0], "patch": picture });
    ask(core, "profile_update", edit).await;
    until(&|worn| numbers_of(worn) == [1, 2] && worn != two).await;

    let agent = Caller::Mcp {
        agent_id: AgentId::new(),
        name: "Agent".to_owned(),
    };
    let call = async |name: &str, params: Value| match core
        .dispatch(env_for(agent.clone(), name, params))
        .await
    {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    };
    let gives = json!({ "profile_id": ids[1], "is_taken": false });
    ask(core, "profile_take", gives).await;
    let seen = call("page_snapshot", json!({ "profile_id": ids[1] })).await;
    let elements = seen["elements"].as_str().unwrap();
    let mut lines = elements.lines();
    let button = lines.find(|line| line.contains("button")).unwrap();
    let is_name = |word: &&str| word.starts_with('e') && word[1..].parse::<u32>().is_ok();
    let button = button.split(' ').find(is_name).unwrap();
    let click = json!({ "profile_id": ids[1], "ref": button });
    call("page_click", click).await;
    // Chromium gives this one the icon of its site.
    until(&|worn| matches!(numbers_of(worn)[..], [1, 1 | 2, 2])).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_has_the_icon_of_its_profile() {
    has_its_own_icon("aliasmode").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_has_the_icon_of_its_profile() {
    has_its_own_icon("camoucat").await;
}
