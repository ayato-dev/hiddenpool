//! A proxy that breaks off, or lets everything through past its server, while a profile is open:
//! nothing goes out any more, until it is back or the person says how to go on.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use common::{TestCore, core_in, core_in_with_system_proxy, put_base, test_core, ui_env};
use hp_core::TestHooks;
use hp_domain::RouteId;
use hp_domain::command::{CommandBus as _, Reply};
use hp_domain::profile::EngineId;
use hp_engines::Packages;
use hp_fingerprint::sample::Entry;
use hp_net::world::{Kind, Outside, Teller, page_with, proxy};
use hp_platform::process::Process;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::task::JoinHandle;

const CHICAGO: Entry = Entry {
    ip: Ipv4Addr::new(198, 51, 100, 1),
    country: "US",
    city: "Chicago",
    point: (-87.63, 41.88),
    network: "Example Net",
};
const TOKYO: Entry = Entry {
    ip: Ipv4Addr::new(198, 51, 100, 2),
    country: "JP",
    city: "Tokyo",
    point: (139.69, 35.69),
    network: "Example Net",
};
const LOS_ANGELES: Entry = Entry {
    ip: Ipv4Addr::new(198, 51, 100, 3),
    country: "US",
    city: "Los Angeles",
    point: (-118.24, 34.05),
    network: "Another Net",
};
const EVANSTON: Entry = Entry {
    ip: Ipv4Addr::new(198, 51, 100, 4),
    country: "US",
    city: "Evanston",
    point: (-87.69, 42.04),
    network: "Example Net",
};
/// Where the clock and the language of the computer of the tests are.
const BERLIN: Entry = Entry {
    ip: Ipv4Addr::new(198, 51, 100, 5),
    country: "DE",
    city: "Berlin",
    point: (13.4, 52.52),
    network: "Home Net",
};
const PATIENCE: Duration = Duration::from_secs(40);

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

async fn session(core: &TestCore) -> Value {
    let all = ask(core, "session_list", json!({})).await;
    all.get(0).cloned().unwrap_or_default()
}

async fn until(core: &TestCore, what: &str, is_so: impl Fn(&Value) -> bool) -> Value {
    let since = Instant::now();
    loop {
        let session = session(core).await;
        if is_so(&session) {
            return session;
        }
        assert!(since.elapsed() < PATIENCE, "{what}: {session}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn is_cut(session: &Value) -> bool {
    !session["cut"].is_null()
}

/// Leads to the proxy at `to` until it is aborted. Then nobody listens there any more.
async fn switch(at: SocketAddr, to: SocketAddr) -> (SocketAddr, JoinHandle<()>) {
    let listener = loop {
        if let Ok(listener) = TcpListener::bind(at).await {
            break listener;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let address = listener.local_addr().unwrap();
    let work = tokio::spawn(async move {
        let mut open = tokio::task::JoinSet::new();
        while let Ok((mut stream, _)) = listener.accept().await {
            open.spawn(async move {
                let Ok(mut server) = TcpStream::connect(to).await else {
                    return;
                };
                let _ = tokio::io::copy_bidirectional(&mut stream, &mut server).await;
            });
        }
    });
    (address, work)
}

async fn route(core: &TestCore, server: SocketAddr) -> Value {
    let list = json!({ "text": format!("socks5://{server}") });
    ask(core, "route_import", list).await["lines"][0]["route_id"].take()
}

/// The program itself goes by a proxy of its own from now on, and may not ask for the address of
/// this computer.
async fn goes_by_a_proxy_itself(core: &TestCore) {
    let elsewhere = Outside::default();
    elsewhere.exits_at(TOKYO.ip).await;
    let own = route(core, proxy(&elsewhere, Kind::Socks5, "", "").await).await;
    let way_of_the_program = json!({ "db": { "network.app_route": own } });
    ask(core, "settings_general_set", way_of_the_program).await;
}

/// Works in the profile until somebody notices that its way leads elsewhere.
async fn works_until_it_is_cut(core: &TestCore, id: &Value) -> Value {
    let since = Instant::now();
    loop {
        let session = session(core).await;
        if is_cut(&session) {
            return session["cut"].clone();
        }
        page(core, id).await;
        assert!(since.elapsed() < PATIENCE, "nobody has noticed");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn core_with_browser() -> TestCore {
    let core = test_core().await;
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join(hp_engines::ENGINES);
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    put_base(core.dir.path(), &[CHICAGO, TOKYO]);
    core
}

/// Opens a new profile behind the route.
async fn open(core: &TestCore, route: &Value) -> Value {
    let new = json!({ "name": "Shop", "engine": "aliasmode", "route_ids": [route] });
    let id = ask(core, "profile_create", new).await["profiles"][0]["id"].take();
    ask(core, "profile_launch", json!({ "profile_ids": [id] })).await;
    until(core, "it opens", |session| session["state"] == "running").await;
    id
}

/// The one that leads out by the route.
fn network_process(core: &TestCore, route: &Value) -> Process {
    let state = std::fs::read(core.dir.path().join("run/state.json")).unwrap();
    let state: Value = serde_json::from_slice(&state).unwrap();
    let mut workers = state["workers"].as_array().unwrap().iter();
    let worker = workers.find(|worker| worker["route_id"] == *route).unwrap();
    let pid = worker["process"]["pid"].as_u64().unwrap();
    Process::open(pid.try_into().unwrap()).unwrap()
}

fn args(core: &TestCore, id: &Value) -> String {
    let folder = core.dir.path().join("profiles").join(id.as_str().unwrap());
    std::fs::read_to_string(folder.join("browser").join("args.txt")).unwrap()
}

/// Where the browser of the profile goes.
fn port_of(core: &TestCore, id: &Value) -> u16 {
    let args = args(core, id);
    let mark = "--proxy-server=socks5://127.0.0.1:";
    let port = args.lines().find_map(|arg| arg.strip_prefix(mark)).unwrap();
    port.parse().unwrap()
}

async fn page(core: &TestCore, id: &Value) -> Option<String> {
    page_of(core, id, "a.test").await
}

/// What a page of the profile gets from the site with this name; `None`: there is no way.
async fn page_of(core: &TestCore, id: &Value, name: &str) -> Option<String> {
    let read = async {
        let entrance = (Ipv4Addr::LOCALHOST, port_of(core, id));
        let mut stream = TcpStream::connect(entrance).await.ok()?;
        let length = u8::try_from(name.len()).ok()?;
        let hello = [&[5, 1, 0, 5, 1, 0, 3, length], name.as_bytes(), &[0, 80]].concat();
        stream.write_all(&hello).await.ok()?;
        let mut answer = [0; 12];
        stream.read_exact(&mut answer).await.ok()?;
        if answer[3] != 0 {
            return None;
        }
        let request = format!("GET / HTTP/1.1\r\nHost: {name}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.ok()?;
        let mut page = String::new();
        stream.read_to_string(&mut page).await.ok()?;
        Some(page)
    };
    tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .ok()?
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_that_lets_through_past_its_server_is_shut_off() {
    let core = core_with_browser().await;
    let outside = Outside::default();
    outside.exits_at(CHICAGO.ip).await;
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let route = route(&core, server).await;
    let id = open(&core, &route).await;
    assert!(page(&core, &id).await.unwrap().contains("198.51.100.1"));

    // Its program has been switched off, and still listens.
    outside.exits_at(TOKYO.ip).await;
    let cut = works_until_it_is_cut(&core, &id).await;
    assert_eq!((&cut["why"], &cut["route_id"]), (&json!("moved"), &route));
    assert_eq!(
        cut["may_be_bare"], false,
        "the computer is known to be elsewhere"
    );
    assert_eq!(cut["place"]["country"], "JP");
    assert_eq!(page(&core, &id).await, None);
    assert_eq!(
        session(&core).await["state"],
        "running",
        "the browser stays"
    );

    // On again: the pages go on by themselves.
    outside.exits_at(CHICAGO.ip).await;
    until(&core, "it is back", |session| !is_cut(session)).await;
    assert!(page(&core, &id).await.unwrap().contains("198.51.100.1"));
}

/// The row still says "Opening", and no site has seen anything yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_that_is_chosen_while_a_profile_opens_is_its_way() {
    for only_now in [false, true] {
        let core = core_with_browser().await;
        let outside = Outside::default();
        outside.exits_at(CHICAGO.ip).await;
        let route = route(&core, proxy(&outside, Kind::Socks5, "", "").await).await;
        let new = json!({ "name": "Shop", "engine": "aliasmode" });
        let id = ask(&core, "profile_create", new).await["profiles"][0]["id"].take();
        // The straight way takes its time.
        let straight = core.dir.path().join("tor");
        let straight = straight.join(RouteId::DIRECT.to_string());
        std::fs::create_dir_all(&straight).unwrap();
        std::fs::write(straight.join("stuck"), "").unwrap();
        let launch = json!({ "profile_ids": [id], "allow_direct": true });
        ask(&core, "profile_launch", launch).await;
        until(&core, "it begins", |session| session["state"] == "starting").await;
        let (name, given) = if only_now {
            let given = json!({ "profile_ids": [id], "route_id": route, "only_now": true });
            ("profile_reroute", given)
        } else {
            let given = json!({ "profile_ids": [id], "route_ids": [route] });
            ("route_distribute", given)
        };
        ask(&core, name, given).await;
        assert_eq!(session(&core).await["state"], "starting");
        std::fs::remove_file(straight.join("stuck")).unwrap();
        let open = until(&core, "it opens", |session| session["state"] == "running").await;
        assert_eq!(open["route_id"], route, "{name}");
        assert!(page(&core, &id).await.unwrap().contains("198.51.100.1"));
        assert!(!args(&core, &id).contains("--restore-last-session"));
    }
}

/// Residential proxies do that all the time.
#[tokio::test(flavor = "multi_thread")]
async fn another_address_of_the_same_country_stops_nothing_and_is_told_of() {
    let core = core_with_browser().await;
    put_base(core.dir.path(), &[CHICAGO, EVANSTON, LOS_ANGELES, TOKYO]);
    let outside = Outside::default();
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let route = route(&core, server).await;
    // Calls are told no address of a proxy that is known to change it.
    outside.exits_at(EVANSTON.ip).await;
    ask(&core, "route_check", json!({ "route_ids": [route] })).await;
    let card = json!({ "route_id": route });
    while ask(&core, "route_get", card.clone()).await["last_check"].is_null() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    outside.exits_at(CHICAGO.ip).await;
    let id = open(&core, &route).await;
    assert!(session(&core).await["new_address"].is_null());

    let moves = async |to: Entry| {
        outside.exits_at(to.ip).await;
        let since = Instant::now();
        loop {
            page(&core, &id).await;
            let session = session(&core).await;
            assert!(!is_cut(&session), "{}: {session}", to.city);
            let now = &session["new_address"]["now"]["ip"];
            if *now == json!(to.ip) || to.ip == CHICAGO.ip && now.is_null() {
                break session["new_address"].clone();
            }
            assert!(since.elapsed() < PATIENCE, "{}: {session}", to.city);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    let told = moves(EVANSTON).await;
    assert_eq!(told["route_id"], route);
    assert_eq!(told["was"]["ip"], json!(CHICAGO.ip));
    assert_eq!(told["was"]["place"]["city"], "Chicago");
    assert_eq!(told["now"]["place"]["city"], "Evanston");
    assert_eq!(told["fits"], true, "the same time zone");
    assert!(page(&core, &id).await.unwrap().contains("198.51.100.4"));

    let told = moves(LOS_ANGELES).await;
    assert_eq!(
        told["was"]["ip"],
        json!(EVANSTON.ip),
        "the one right before"
    );
    assert_eq!(told["fits"], false, "the browser tells the time of Chicago");

    let told = moves(EVANSTON).await;
    assert_eq!(told["fits"], true, "it has been there before");

    // Back at the first one there is nothing to tell.
    assert!(moves(CHICAGO).await.is_null());

    outside.exits_at(TOKYO.ip).await;
    let since = Instant::now();
    while !is_cut(&session(&core).await) {
        page(&core, &id).await;
        assert!(since.elapsed() < PATIENCE, "another country");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Whether a datagram of the profile comes out at the `radio`.
async fn sends(core: &TestCore, id: &Value, radio: &UdpSocket) -> bool {
    let request = [5, 3, 0, 1, 0, 0, 0, 0, 0, 0];
    let (_control, port) = hp_net::world::ask(port_of(core, id), &request)
        .await
        .unwrap();
    let page = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let packet = [&[0, 0, 0, 3, 10][..], b"radio.test", &[0, 80], b"hello"].concat();
    for _ in 0..3 {
        page.send_to(&packet, (Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let mut packet = [0; 64];
        let heard = tokio::time::timeout(Duration::from_secs(1), radio.recv(&mut packet));
        if let Ok(heard) = heard.await {
            assert_eq!(heard.unwrap(), 5);
            return true;
        }
    }
    false
}

/// The next server of the program is in the same country, but carries no datagrams, and the program
/// sends them past it.
#[tokio::test(flavor = "multi_thread")]
async fn datagrams_do_not_leave_past_a_server_that_carries_none() {
    let core = core_with_browser().await;
    put_base(core.dir.path(), &[CHICAGO, EVANSTON, TOKYO]);
    let outside = Outside::default();
    outside.exits_at(CHICAGO.ip).await;
    let radio = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    outside.names("radio.test", radio.local_addr().unwrap());
    let route = route(&core, proxy(&outside, Kind::Socks5, "", "").await).await;
    let id = open(&core, &route).await;
    assert!(sends(&core, &id, &radio).await);

    outside.exits_at(EVANSTON.ip).await;
    outside.stun("stun.test", TOKYO.ip).await;
    let since = Instant::now();
    while session(&core).await["new_address"].is_null() {
        page(&core, &id).await;
        assert!(since.elapsed() < PATIENCE, "nobody has noticed");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let goes_on = async || {
        while page(&core, &id).await.is_none() {
            assert!(since.elapsed() < PATIENCE, "the pages do not go on");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    goes_on().await;
    assert!(!sends(&core, &id, &radio).await);
    // The next process of the way knows it too.
    let process = network_process(&core, &route);
    process.terminate().unwrap();
    process.exited().await.unwrap();
    goes_on().await;
    assert!(!sends(&core, &id, &radio).await);
}

/// Its connections break when it is switched off, and that is enough to stop the next ones.
#[tokio::test(flavor = "multi_thread")]
async fn no_page_opens_past_a_program_that_breaks_off() {
    let core = core_with_browser().await;
    let outside = Outside::default();
    outside.exits_at(CHICAGO.ip).await;
    outside.says("shop.test", page_with("a shop")).await;
    let teller = Teller::at(&outside, "a.test", CHICAGO.ip).await;
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let route = route(&core, server).await;
    let id = open(&core, &route).await;
    tokio::time::timeout(PATIENCE, teller.is_held())
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let shop = page_of(&core, &id, "shop.test").await;
    assert!(shop.unwrap().contains("a shop"));

    outside.exits_at(TOKYO.ip).await;
    outside.asked();
    teller.switches(TOKYO.ip);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut asked = Vec::new();
    while !is_cut(&session(&core).await) {
        let late = page_of(&core, &id, "shop.test");
        let late = tokio::time::timeout(Duration::from_millis(300), late).await;
        assert!(!matches!(late, Ok(Some(_))), "a page has opened");
        asked.extend(outside.asked());
    }
    assert!(!asked.iter().any(|name| name == "shop.test"));
    assert_eq!(session(&core).await["cut"]["place"]["country"], "JP");

    outside.exits_at(CHICAGO.ip).await;
    until(&core, "it is back", |session| !is_cut(session)).await;
    assert!(page_of(&core, &id, "shop.test").await.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_goes_on_the_way_the_person_says() {
    let core = core_with_browser().await;
    let (home, abroad) = (Outside::default(), Outside::default());
    home.exits_at(CHICAGO.ip).await;
    abroad.exits_at(TOKYO.ip).await;
    let nowhere = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let server = proxy(&home, Kind::Socks5, "", "").await;
    let (address, works) = switch(nowhere, server).await;
    let first = route(&core, address).await;
    let second = route(&core, proxy(&abroad, Kind::Socks5, "", "").await).await;
    let id = open(&core, &first).await;

    works.abort();
    let _ = works.await;
    assert_eq!(page(&core, &id).await, None);
    let cut = until(&core, "it is cut", is_cut).await["cut"].take();
    assert_eq!((&cut["why"], &cut["route_id"]), (&json!("proxy"), &first));

    // One that does not work either does not cost the person the open browser.
    let same = json!({ "profile_ids": [id], "route_id": first });
    let refused = core.dispatch(ui_env("profile_reroute", same)).await;
    assert!(format!("{refused:?}").contains("way_broken"), "{refused:?}");
    assert!(is_cut(&session(&core).await));

    let other = json!({ "profile_ids": [id], "route_id": second });
    ask(&core, "profile_reroute", other).await;
    let is_open = |session: &Value| session["state"] == "running" && !is_cut(session);
    until(&core, "it opens again", is_open).await;
    let started = args(&core, &id);
    assert!(started.contains("--restore-last-session"), "{started}");
    assert!(started.contains(r#""timezone":"Asia/Tokyo""#), "{started}");
    assert!(page(&core, &id).await.unwrap().contains("198.51.100.2"));
    let card = ask(&core, "profile_get", json!({ "profile_id": id })).await;
    assert_eq!(card["route_id"], second);

    // Without a proxy only this once.
    let direct = json!({ "profile_ids": [id], "route_id": RouteId::DIRECT, "only_now": true });
    ask(&core, "profile_reroute", direct).await;
    let is_bare = |session: &Value| {
        session["state"] == "running" && session["route_id"] == json!(RouteId::DIRECT)
    };
    until(&core, "it goes on without one", is_bare).await;
    let card = ask(&core, "profile_get", json!({ "profile_id": id })).await;
    assert_eq!(card["route_id"], second);
    let stop = json!({ "profile_ids": [id], "force": true });
    ask(&core, "profile_stop", stop).await;
    until(&core, "it closes", Value::is_null).await;
    ask(&core, "profile_launch", json!({ "profile_ids": [id] })).await;
    let again = until(&core, "it opens", |session| session["state"] == "running").await;
    assert_eq!(again["route_id"], second);
    let started = args(&core, &id);
    assert!(started.contains(r#""timezone":"Asia/Tokyo""#), "{started}");
    assert!(!started.contains("--restore-last-session"), "{started}");
}

/// Whoever goes on by the same way would lose the browser that is open, and show this computer.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_goes_on_through_a_program_that_is_switched_off() {
    let core = core_with_browser().await;
    core.shows(TOKYO.ip).await;
    let outside = Outside::default();
    outside.exits_at(CHICAGO.ip).await;
    let route = route(&core, proxy(&outside, Kind::Socks5, "", "").await).await;
    let id = open(&core, &route).await;
    outside.exits_at(TOKYO.ip).await;
    assert_eq!(works_until_it_is_cut(&core, &id).await["why"], "bare");
    let mut same = json!({ "profile_ids": [id], "route_id": route, "only_now": true });
    let refused = core.dispatch(ui_env("profile_reroute", same.clone())).await;
    assert!(format!("{refused:?}").contains("way_bare"), "{refused:?}");
    assert_eq!(session(&core).await["state"], "running");
    assert_eq!(page(&core, &id).await, None);

    same["allow_bare"] = json!(true);
    ask(&core, "profile_reroute", same).await;
    let is_open = |session: &Value| session["state"] == "running" && !is_cut(session);
    until(&core, "it opens again", is_open).await;
    assert!(page(&core, &id).await.unwrap().contains("198.51.100.2"));
}

/// Nobody knows the address of this computer, but its clock tells that it is not there.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_in_another_country_is_not_taken_for_this_computer() {
    let core = core_with_browser().await;
    goes_by_a_proxy_itself(&core).await;
    let outside = Outside::default();
    outside.exits_at(CHICAGO.ip).await;
    let route = route(&core, proxy(&outside, Kind::Socks5, "", "").await).await;
    let id = open(&core, &route).await;
    outside.exits_at(TOKYO.ip).await;
    let cut = works_until_it_is_cut(&core, &id).await;
    assert_eq!(
        (&cut["why"], &cut["may_be_bare"]),
        (&json!("moved"), &json!(false))
    );
    let same = json!({ "profile_ids": [id], "route_id": route, "only_now": true });
    ask(&core, "profile_reroute", same).await;
    let is_open = |session: &Value| session["state"] == "running" && !is_cut(session);
    until(&core, "it opens again", is_open).await;
}

/// Nobody knows the address of this computer, and its clock tells that it is there.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_goes_on_through_a_program_that_may_be_switched_off_has_to_say_so() {
    let core = core_with_browser().await;
    put_base(core.dir.path(), &[CHICAGO, TOKYO, BERLIN]);
    goes_by_a_proxy_itself(&core).await;
    let outside = Outside::default();
    outside.exits_at(CHICAGO.ip).await;
    let route = route(&core, proxy(&outside, Kind::Socks5, "", "").await).await;
    let id = open(&core, &route).await;
    outside.exits_at(BERLIN.ip).await;
    let cut = works_until_it_is_cut(&core, &id).await;
    assert_eq!(
        (&cut["why"], &cut["may_be_bare"]),
        (&json!("moved"), &json!(true))
    );

    let mut same = json!({ "profile_ids": [id], "route_id": route, "only_now": true });
    let refused = core.dispatch(ui_env("profile_reroute", same.clone())).await;
    assert!(format!("{refused:?}").contains("way_unsure"), "{refused:?}");
    assert_eq!(session(&core).await["state"], "running");
    same["allow_bare"] = json!(true);
    ask(&core, "profile_reroute", same).await;
    let is_open = |session: &Value| session["state"] == "running" && !is_cut(session);
    until(&core, "it opens again", is_open).await;
    assert!(page(&core, &id).await.unwrap().contains("198.51.100.5"));
}

/// "Only now" is said of the way, and its own proxy is what the profile takes at the next start too.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_that_starts_anew_through_its_own_proxy_stays_fitted_to_its_new_place() {
    let core = core_with_browser().await;
    put_base(core.dir.path(), &[CHICAGO, LOS_ANGELES, TOKYO]);
    let (home, abroad) = (Outside::default(), Outside::default());
    home.exits_at(CHICAGO.ip).await;
    abroad.exits_at(TOKYO.ip).await;
    let own = route(&core, proxy(&home, Kind::Socks5, "", "").await).await;
    let other = route(&core, proxy(&abroad, Kind::Socks5, "", "").await).await;
    let id = open(&core, &own).await;
    let tells = |zone: &str| args(&core, &id).contains(&format!(r#""timezone":"{zone}""#));
    assert!(tells("America/Chicago"));

    let goes_on = async |route: &Value, zone: &str| {
        let way = json!({ "profile_ids": [id], "route_id": route, "only_now": true });
        ask(&core, "profile_reroute", way).await;
        let is_anew = |session: &Value| session["state"] == "running" && tells(zone);
        until(&core, zone, is_anew).await;
    };
    let opens_again = async || {
        let stop = json!({ "profile_ids": [id], "force": true });
        ask(&core, "profile_stop", stop).await;
        until(&core, "it closes", Value::is_null).await;
        ask(&core, "profile_launch", json!({ "profile_ids": [id] })).await;
        until(&core, "it opens without a question", |session| {
            session["state"] == "running"
        })
        .await;
    };
    home.exits_at(LOS_ANGELES.ip).await;
    goes_on(&own, "America/Los_Angeles").await;
    opens_again().await;
    assert!(tells("America/Los_Angeles"));

    // The place of another proxy is forgotten with it.
    goes_on(&other, "Asia/Tokyo").await;
    opens_again().await;
    assert!(tells("America/Los_Angeles"));
}

/// The server of the person may be in their own city, and their own address unknown: the network
/// tells the two apart.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_is_switched_off_is_not_taken_for_its_server_next_door() {
    let next_door = Entry {
        ip: Ipv4Addr::new(198, 51, 100, 3),
        network: "Home Net",
        ..CHICAGO
    };
    let core = core_with_browser().await;
    put_base(core.dir.path(), &[CHICAGO, next_door]);
    goes_by_a_proxy_itself(&core).await;
    let outside = Outside::default();
    outside.exits_at(CHICAGO.ip).await;
    let route = route(&core, proxy(&outside, Kind::Socks5, "", "").await).await;
    let id = open(&core, &route).await;
    assert!(page(&core, &id).await.is_some());

    outside.exits_at(next_door.ip).await;
    let cut = works_until_it_is_cut(&core, &id).await;
    assert_eq!(cut["may_be_bare"], true, "{cut}");
    assert_eq!(page(&core, &id).await, None);
}

/// The provider of this computer gives it several addresses, and the server is in its country.
#[tokio::test(flavor = "multi_thread")]
async fn another_address_of_the_provider_is_not_taken_for_one_of_the_proxy() {
    let own = Entry {
        ip: Ipv4Addr::new(198, 51, 100, 6),
        ..BERLIN
    };
    let server = Entry {
        ip: Ipv4Addr::new(198, 51, 100, 7),
        network: "Example Net",
        ..BERLIN
    };
    let core = core_with_browser().await;
    put_base(core.dir.path(), &[own, server, BERLIN]);
    core.shows(own.ip).await;
    let outside = Outside::default();
    outside.exits_at(server.ip).await;
    let route = route(&core, proxy(&outside, Kind::Socks5, "", "").await).await;
    let id = open(&core, &route).await;
    outside.exits_at(BERLIN.ip).await;
    let cut = works_until_it_is_cut(&core, &id).await;
    assert_eq!(cut["may_be_bare"], true, "{cut}");
}

/// The browser that is open belongs to the server it has begun with.
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_proxy_does_not_take_over_an_open_browser() {
    let core = core_with_browser().await;
    let (home, abroad) = (Outside::default(), Outside::default());
    home.exits_at(CHICAGO.ip).await;
    abroad.exits_at(TOKYO.ip).await;
    let route = route(&core, proxy(&home, Kind::Socks5, "", "").await).await;
    let id = open(&core, &route).await;
    assert!(page(&core, &id).await.is_some());
    let old = network_process(&core, &route);

    let other = proxy(&abroad, Kind::Socks5, "", "").await;
    let way = json!({ "kind": "proxy", "protocol": "socks5", "host": "127.0.0.1",
        "port": other.port() });
    ask(
        &core,
        "route_update",
        json!({ "route_id": route, "way": way }),
    )
    .await;
    let new = json!({ "name": "Bank", "engine": "aliasmode", "route_ids": [route] });
    let bank = ask(&core, "profile_create", new).await["profiles"][0]["id"].take();
    ask(&core, "profile_launch", json!({ "profile_ids": [bank] })).await;
    let both = Instant::now();
    while ask(&core, "session_list", json!({})).await[1]["state"] != "running" {
        assert!(both.elapsed() < PATIENCE, "the other one does not open");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    old.terminate().unwrap();
    old.exited().await.unwrap();
    let cut = async {
        loop {
            let sessions = ask(&core, "session_list", json!({})).await;
            let mut sessions = sessions.as_array().unwrap().iter();
            let shop = sessions
                .find(|session| session["profile_id"] == id)
                .unwrap();
            if is_cut(shop) {
                return shop["cut"]["place"]["country"].clone();
            }
            let page = page(&core, &id).await.unwrap_or_default();
            assert!(
                !page.contains("198.51.100.2"),
                "it goes out at the other one"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    assert_eq!(tokio::time::timeout(PATIENCE, cut).await.unwrap(), "JP");
    // The other browser has lost nothing.
    assert!(page(&core, &bank).await.unwrap().contains("198.51.100.2"));
}

/// The program is started again while the network of a profile is shut.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_that_is_found_shut_opens_when_its_proxy_is_back() {
    let outside = Outside::default();
    outside.exits_at(CHICAGO.ip).await;
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let (address, works) = switch((Ipv4Addr::LOCALHOST, 0).into(), server).await;
    // It ends at once, and only its processes go on: as after a crash.
    let before = tokio::runtime::Runtime::new().unwrap();
    let first = before.spawn(async move {
        let core = core_with_browser().await;
        let route = route(&core, address).await;
        let id = open(&core, &route).await;
        works.abort();
        let _ = works.await;
        page(&core, &id).await;
        until(&core, "it is cut", is_cut).await;
        (core.dir, id)
    });
    let (dir, id) = first.await.unwrap();
    before.shutdown_background();

    let core = core_in(dir, TestHooks::default()).await;
    let _works = switch(address, server).await;
    let since = Instant::now();
    while page(&core, &id).await.is_none() {
        assert!(since.elapsed() < PATIENCE, "it stays shut for ever");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Runs `first` as a program that ends at once and leaves its processes behind: as after a crash.
fn crashed<T: Send + 'static>(first: impl Future<Output = T> + Send + 'static) -> T {
    let before = tokio::runtime::Runtime::new().unwrap();
    let left = before.block_on(first);
    before.shutdown_background();
    left
}

/// The way of a browser that is open has been changed, and then the program has crashed.
#[test]
fn a_browser_goes_on_by_its_old_way_after_a_crash_too() {
    let world = tokio::runtime::Runtime::new().unwrap();
    let (home, abroad) = (Outside::default(), Outside::default());
    let (server, other) = world.block_on(async {
        home.exits_at(CHICAGO.ip).await;
        abroad.exits_at(TOKYO.ip).await;
        let server = proxy(&home, Kind::Socks5, "", "").await;
        (server, proxy(&abroad, Kind::Socks5, "", "").await)
    });
    let (dir, id, route) = crashed(async move {
        let core = core_with_browser().await;
        let route = route(&core, server).await;
        let id = open(&core, &route).await;
        assert!(page(&core, &id).await.is_some());
        let way = json!({ "kind": "proxy", "protocol": "socks5", "host": "127.0.0.1",
            "port": other.port() });
        let change = json!({ "route_id": route, "way": way });
        ask(&core, "route_update", change).await;
        (core.dir, id, route)
    });

    world.block_on(async {
        let core = core_in(dir, TestHooks::default()).await;
        put_base(core.dir.path(), &[CHICAGO, TOKYO]);
        // Longer than a process waits for a port that somebody else has.
        tokio::time::sleep(Duration::from_secs(7)).await;
        assert_eq!(session(&core).await["state"], "running");
        assert!(page(&core, &id).await.unwrap().contains("198.51.100.1"));
        let new = json!({ "name": "Bank", "engine": "aliasmode", "route_ids": [route] });
        let bank = ask(&core, "profile_create", new).await["profiles"][0]["id"].take();
        ask(&core, "profile_launch", json!({ "profile_ids": [bank] })).await;
        let since = Instant::now();
        while !page_if_open(&core, &bank).await.contains("198.51.100.2") {
            assert!(since.elapsed() < PATIENCE, "a new one goes the new way");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(page(&core, &id).await.unwrap().contains("198.51.100.1"));
    });
}

async fn page_if_open(core: &TestCore, id: &Value) -> String {
    let folder = core.dir.path().join("profiles").join(id.as_str().unwrap());
    if !folder.join("browser").join("args.txt").exists() {
        return String::new();
    }
    page(core, id).await.unwrap_or_default()
}

/// A VPN program has set the proxy of the system since the last run of the program.
#[test]
fn after_a_crash_a_new_profile_without_a_proxy_goes_by_the_proxy_of_the_system() {
    static SYSTEM: Mutex<Option<String>> = Mutex::new(None);
    let direct = |name: &str| json!({ "name": name, "engine": "aliasmode" });
    let shop = direct("Shop");
    let dir = crashed(async move {
        let core = core_with_browser().await;
        let id = ask(&core, "profile_create", shop).await["profiles"][0]["id"].take();
        let launch = json!({ "profile_ids": [id], "allow_direct": true });
        ask(&core, "profile_launch", launch).await;
        until(&core, "it opens", |session| session["state"] == "running").await;
        core.dir
    });

    let world = tokio::runtime::Runtime::new().unwrap();
    world.block_on(async {
        let outside = Outside::default();
        outside.exits_at(TOKYO.ip).await;
        let client = proxy(&outside, Kind::Http, "", "").await;
        *SYSTEM.lock().unwrap() = Some(client.to_string());
        let core = core_in_with_system_proxy(dir, || SYSTEM.lock().unwrap().clone()).await;
        let bank = ask(&core, "profile_create", direct("Bank")).await["profiles"][0]["id"].take();
        let launch = json!({ "profile_ids": [bank], "allow_direct": true });
        ask(&core, "profile_launch", launch).await;
        let since = Instant::now();
        while !page_if_open(&core, &bank).await.contains("198.51.100.2") {
            assert!(
                since.elapsed() < PATIENCE,
                "it goes past the proxy of the system"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
}
