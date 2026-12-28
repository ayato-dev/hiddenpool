//! Profiles behind proxies: what must be true before their browsers start.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{
    TestCore, core_after, core_with_system_proxy, env_for, next_event, put_base, test_core, ui_env,
};
use hp_domain::command::{Caller, CommandBus as _, Reply};
use hp_domain::event::CoreEvent;
use hp_domain::identity::{Machine, ReplaceReason};
use hp_domain::profile::EngineId;
use hp_domain::route::NetProblem;
use hp_domain::session::{LaunchProblem, Session, SessionState};
use hp_domain::{AgentId, Clock as _, ProfileId, RouteId, SystemClock};
use hp_engines::{EngineIndex, Packages, TOOLS};
use hp_fingerprint::sample::Entry;
use hp_net::world::{Kind, Outside, page_with, proxy, vpn};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, watch};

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
/// Where the clock and the language of the computer of the tests are.
const BERLIN: Entry = Entry {
    ip: Ipv4Addr::new(198, 51, 100, 4),
    country: "DE",
    city: "Berlin",
    point: (13.4, 52.52),
    network: "Example Net",
};
const OSAKA: Entry = Entry {
    ip: Ipv4Addr::new(198, 51, 100, 3),
    city: "Osaka",
    ..TOKYO
};

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

struct Shop {
    core: TestCore,
    outside: Outside,
    route: Value,
    profile: Value,
}

/// A profile that goes online through a proxy of an unknown kind in the world `outside`.
async fn shop() -> Shop {
    shop_in(test_core().await).await
}

async fn shop_in(core: TestCore) -> Shop {
    let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    let engines = core.dir.path().join(hp_engines::ENGINES);
    Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
    put_base(core.dir.path(), &[CHICAGO, TOKYO, OSAKA, BERLIN]);

    let outside = Outside::default();
    let server = proxy(&outside, Kind::Socks5, "alice", "s3cret").await;
    let list = json!({ "text": format!("{server}:alice:s3cret") });
    let route = ask(&core, "route_import", list).await["lines"][0]["route_id"].take();
    let profile = json!({ "name": "Shop", "engine": "aliasmode", "route_ids": [route] });
    let profile = ask(&core, "profile_create", profile).await["profiles"][0]["id"].take();
    Shop {
        core,
        outside,
        route,
        profile,
    }
}

impl Shop {
    async fn launch(&self, wish: &str) -> SessionState {
        self.launch_with(json!({ "on_geo_mismatch": wish })).await
    }

    /// Opens the profile and waits until it runs or fails.
    async fn launch_with(&self, mut params: Value) -> SessionState {
        params["profile_ids"] = json!([self.profile]);
        ask(&self.core, "profile_launch", params).await;
        for _ in 0..1500 {
            let sessions = ask(&self.core, "session_list", json!({})).await;
            let sessions: Vec<Session> = serde_json::from_value(sessions).unwrap();
            let own = sessions
                .iter()
                .find(|session| json!(session.profile_id) == self.profile);
            match own.map(|session| session.state.clone()) {
                Some(SessionState::Queued | SessionState::Starting) | None => {}
                Some(state) => return state,
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("it neither runs nor fails");
    }

    async fn runs(&self, wish: &str) {
        let state = self.launch(wish).await;
        assert!(matches!(state, SessionState::Running { .. }), "{state:?}");
    }

    async fn fails(&self, wish: &str) -> LaunchProblem {
        match self.launch(wish).await {
            SessionState::Failed(problem) => problem,
            other => panic!("{other:?}"),
        }
    }

    async fn close(&self) {
        let params = json!({ "profile_ids": [self.profile], "force": true });
        ask(&self.core, "profile_stop", params).await;
        while !ask(&self.core, "session_list", json!({}))
            .await
            .as_array()
            .unwrap()
            .is_empty()
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn args(&self) -> Option<String> {
        let folder = self
            .core
            .dir
            .path()
            .join("profiles")
            .join(self.profile.as_str().unwrap());
        std::fs::read_to_string(folder.join("browser").join("args.txt")).ok()
    }

    async fn card(&self) -> Value {
        ask(&self.core, "route_get", json!({ "route_id": self.route })).await
    }

    /// Presses "Check".
    async fn begin_check(&self) {
        let check = json!({ "route_ids": [self.route] });
        ask(&self.core, "route_check", check).await;
    }

    /// Presses "Check" and waits for the result.
    async fn check(&self) -> Value {
        self.begin_check().await;
        self.checked().await
    }

    async fn checked(&self) -> Value {
        loop {
            let list = ask(&self.core, "route_list", json!({})).await;
            if list["checking"].as_array().unwrap().is_empty() {
                return self.card().await["last_check"].clone();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// Pages that tell everybody the same address, but only when they are let.
struct Held {
    asked: Arc<Semaphore>,
    is_let: watch::Sender<bool>,
}

impl Held {
    async fn in_the_place_of_the_services(outside: &Outside, ip: Ipv4Addr) -> Self {
        let pages = TcpListener::bind("127.0.0.1:0").await.unwrap();
        for name in ["a.test", "b.test", "c.test"] {
            outside.names(name, pages.local_addr().unwrap());
        }
        let held = Self {
            asked: Arc::new(Semaphore::new(0)),
            is_let: watch::Sender::new(false),
        };
        let (asked, is_let) = (Arc::clone(&held.asked), held.is_let.subscribe());
        tokio::spawn(async move {
            while let Ok((mut page, _)) = pages.accept().await {
                asked.add_permits(1);
                let mut is_let = is_let.clone();
                tokio::spawn(async move {
                    // A connection closed with something unread in it loses the answer as well.
                    let _ = page.read(&mut [0; 4096]).await;
                    let _ = is_let.wait_for(|is_let| *is_let).await;
                    let answer = page_with(&ip.to_string());
                    let _ = page.write_all(answer.as_bytes()).await;
                });
            }
        });
        held
    }

    /// Waits until a check has asked all three.
    async fn are_asked(&self) {
        self.asked.acquire_many(3).await.unwrap().forget();
    }

    fn answer(&self) {
        self.is_let.send_replace(true);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_more_proxies_are_checked_at_once_than_the_settings_allow() {
    let shop = shop().await;
    let limit = json!({ "file": { "limits": { "parallel_checks": 1 } } });
    ask(&shop.core, "settings_general_set", limit).await;
    let held = Held::in_the_place_of_the_services(&shop.outside, CHICAGO.ip).await;
    let server = proxy(&shop.outside, Kind::Socks5, "", "").await;
    let list = json!({ "text": format!("socks5://{server}") });
    let other = ask(&shop.core, "route_import", list).await["lines"][0]["route_id"].take();
    let both = json!({ "route_ids": [shop.route, other] });
    ask(&shop.core, "route_check", both).await;
    held.are_asked().await;
    let next = tokio::time::timeout(Duration::from_secs(1), held.are_asked()).await;
    assert!(next.is_err(), "the second one has not waited");
    held.answer();
    held.are_asked().await;
    assert_eq!(shop.checked().await["ip"], json!(CHICAGO.ip));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_check_is_told_together_with_its_proxy() {
    let shop = shop().await;
    shop.outside.exits_at(CHICAGO.ip).await;
    let mut events = shop.core.subscribe();
    shop.begin_check().await;
    let card = loop {
        if let CoreEvent::RouteChecked { card, is_checking } = next_event(&mut events).await {
            assert!(!is_checking);
            break card;
        }
    };
    assert_eq!(json!(card.id), shop.route);
    assert_eq!(card.last_check.unwrap().ip(), Some(CHICAGO.ip.into()));
}

/// The browser that is open keeps the process of the old proxy, and a check goes on there.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_tells_nothing_of_a_proxy_that_was_changed_meanwhile() {
    let shop = shop().await;
    shop.outside.exits_at(CHICAGO.ip).await;
    shop.runs("fail").await;

    let held = Held::in_the_place_of_the_services(&shop.outside, CHICAGO.ip).await;
    shop.begin_check().await;
    held.are_asked().await;
    let other = json!({ "kind": "proxy", "protocol": "socks5", "host": "198.51.100.77",
        "port": 1080, "login": "alice" });
    let change = json!({ "route_id": shop.route, "way": other });
    ask(&shop.core, "route_update", change).await;
    held.answer();
    assert_eq!(shop.checked().await, Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_profile_takes_the_place_of_its_proxy() {
    let shop = shop().await;
    shop.outside.exits_at(CHICAGO.ip).await;
    shop.runs("fail").await;
    let args = shop.args().unwrap();
    for wanted in [
        r#""timezone":"America/Chicago""#,
        r#""accept_languages":"en-US,en""#,
        "--proxy-bypass-list=<-loopback>\n",
    ] {
        assert!(args.contains(wanted), "no {wanted} in {args}");
    }
    assert!(!args.contains("--disable-quic"), "the datagrams came back");

    let card = shop.card().await;
    assert_eq!(
        (&card["protocol"], &card["password"]),
        (&json!("socks5"), &json!("set"))
    );
    let place = json!({ "country": "US", "city": "Chicago", "time_zone": "America/Chicago",
        "point": { "latitude": 41_880_000, "longitude": -87_630_000 }, "network": "Example Net" });
    assert_eq!(card["last_check"]["place"], place);
    let shown = async || {
        let profile = json!({ "profile_id": shop.profile });
        ask(&shop.core, "fingerprint_get", profile).await
    };
    let fitted = shown().await;
    assert_eq!(
        fitted["history"],
        json!([]),
        "the proxy tells its place again"
    );
    shop.close().await;
    // Nothing to fit any more.
    shop.runs("fail").await;
    assert_eq!(shown().await["identity"], fitted["identity"]);
}

/// Version 0.2.2 told the browser of a profile with a User-Agent of its own nothing about fonts, and
/// pages found all that are installed.
#[tokio::test(flavor = "multi_thread")]
async fn a_user_agent_of_0_2_2_does_not_open_the_fonts_of_the_person() {
    let shop = shop().await;
    shop.outside.exits_at(CHICAGO.ip).await;
    let id: ProfileId = serde_json::from_value(shop.profile.clone()).unwrap();
    let identities = shop.core.store.identities();
    let (mut old, _) = identities.get(id).await.unwrap();
    let words = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/140.0.0.0 Safari/537.36";
    old.machine = Machine::ALIASMODE;
    old.user_agent = Some(words.to_owned());
    let stored = identities.replace(id, old, ReplaceReason::Edit).await;
    stored.unwrap();

    // The start fits the profile to its proxy, and the next one finds it fitted.
    for _ in 0..2 {
        shop.runs("fail").await;
        let args = shop.args().unwrap();
        assert!(args.contains("America/Chicago"), "{args}");
        assert!(args.contains("enumeration_allowlist"), "{args}");
        shop.close().await;
    }
    let of = json!({ "profile_id": shop.profile });
    let shown = ask(&shop.core, "fingerprint_get", of).await;
    assert_ne!(shown["identity"]["machine"]["fonts"], Value::Null);
    // Without the words it is still this computer, and not the one the engine would draw.
    let usual = json!({ "profile_id": shop.profile, "user_agent": "" });
    ask(&shop.core, "fingerprint_update", usual).await;
    let (now, _) = identities.get(id).await.unwrap();
    assert!(now.user_agent.is_none() && !now.is_drawn(), "{now:?}");
}

/// Up to version 0.2.2 the engine drew a machine from the seed. Sites that know it go on seeing it.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_of_0_2_2_changes_only_before_its_first_start() {
    let shop = shop().await;
    shop.outside.exits_at(CHICAGO.ip).await;
    let id: ProfileId = serde_json::from_value(shop.profile.clone()).unwrap();
    let identities = shop.core.store.identities();
    let opened_as_before = async || {
        let (mut old, _) = identities.get(id).await.unwrap();
        old.machine = Machine::AliasMode {
            cores: Some(4),
            memory: None,
            fonts: Vec::new(),
        };
        let stored = identities.replace(id, old, ReplaceReason::Edit).await;
        stored.unwrap();
        let mut seen = Vec::new();
        for _ in 0..2 {
            shop.runs("fail").await;
            seen.push(shop.args().unwrap());
            shop.close().await;
        }
        seen
    };
    for args in opened_as_before().await {
        assert!(args.contains(r#""logical_cores":4"#), "{args}");
        assert!(!args.contains("--fingerprint="), "{args}");
    }
    for args in opened_as_before().await {
        let cores = "--fingerprint-hardware-concurrency=4";
        assert!(
            args.contains("--fingerprint=") && args.contains(cores),
            "{args}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_that_moved_is_a_question() {
    let shop = shop().await;
    shop.outside.exits_at(CHICAGO.ip).await;
    shop.runs("fail").await;
    shop.close().await;
    shop.outside.exits_at(TOKYO.ip).await;
    assert_eq!(shop.check().await["ip"], "198.51.100.2");

    let LaunchProblem::Geo(question) = shop.fails("fail").await else {
        panic!("no question")
    };
    assert_eq!(question.place.unwrap().country, "JP");
    let zone = question.time_zone.unwrap();
    assert_eq!(
        (zone.own.as_deref(), zone.wanted.as_str()),
        (Some("America/Chicago"), "Asia/Tokyo")
    );
    assert_eq!(question.language.unwrap().wanted, "ja-JP");

    // An agent answers for one start, and not for the person.
    let agent = Caller::Mcp {
        agent_id: AgentId::new(),
        name: "Claude".to_owned(),
    };
    let launch = json!({ "profile_ids": [shop.profile], "on_geo_mismatch": "as_is", "wait_s": 30 });
    let launch = env_for(agent, "profile_launch", launch);
    let Reply::Done(opened) = shop.core.dispatch(launch).await.unwrap() else {
        panic!("no answer")
    };
    assert_eq!(opened[0]["state"], "running", "{opened}");
    shop.close().await;
    let asks = shop.fails("fail").await;
    assert!(matches!(asks, LaunchProblem::Geo(_)), "{asks:?}");

    // "As it is" once is "as it is" for this place, but not for another.
    shop.runs("as_is").await;
    assert!(
        shop.args()
            .unwrap()
            .contains(r#""timezone":"America/Chicago""#)
    );
    shop.close().await;
    shop.runs("fail").await;
    shop.close().await;
    shop.runs("align").await;
    assert!(shop.args().unwrap().contains(r#""timezone":"Asia/Tokyo""#));
    shop.close().await;
    shop.outside.exits_at(CHICAGO.ip).await;
    shop.check().await;
    assert!(matches!(shop.fails("fail").await, LaunchProblem::Geo(_)));
}

/// K5: whatever is wrong with the way, the browser does not start.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_does_not_start_without_a_way_it_knows() {
    let shop = shop().await;
    // The kind of the proxy can be told, but nothing behind it answers.
    assert_eq!(shop.fails("as_is").await, LaunchProblem::ExitUnknown);

    shop.outside.exits_at(Ipv4Addr::new(9, 9, 9, 9)).await;
    let unknown = LaunchProblem::PlaceUnknown {
        ip: Ipv4Addr::new(9, 9, 9, 9).into(),
    };
    assert_eq!(shop.fails("as_is").await, unknown);

    for (name, ip) in [
        ("a.test", CHICAGO.ip),
        ("b.test", TOKYO.ip),
        ("c.test", OSAKA.ip),
    ] {
        shop.outside.says(name, page_with(&ip.to_string())).await;
    }
    shop.check().await;
    assert_eq!(shop.fails("as_is").await, LaunchProblem::ExitChanging);

    let wrong = json!({ "route_id": shop.route, "password": "wrong" });
    ask(&shop.core, "route_update", wrong).await;
    let rejected = LaunchProblem::Proxy {
        hop: 0,
        reason: NetProblem::Rejected,
    };
    assert_eq!(shop.fails("as_is").await, rejected);
    assert_eq!(
        shop.card().await["last_check"]["problem"]["problem"],
        "rejected"
    );
    let right = json!({ "route_id": shop.route, "password": "s3cret" });
    ask(&shop.core, "route_update", right).await;
    assert_eq!(
        shop.card().await["last_check"],
        Value::Null,
        "an old result about another proxy"
    );

    std::fs::remove_dir_all(shop.core.dir.path().join("geo")).unwrap();
    assert_eq!(shop.fails("as_is").await, LaunchProblem::NoGeoBase);
    assert_eq!(shop.args(), None, "the browser has started");
}

/// A site that has both sees the profile in two countries.
#[tokio::test(flavor = "multi_thread")]
async fn an_address_of_ipv6_in_another_country_is_told_of() {
    let shop = shop().await;
    shop.outside.exits_at(CHICAGO.ip).await;
    for (entry, country) in [(CHICAGO, Value::Null), (TOKYO, json!("JP"))] {
        let six = entry.ip.to_ipv6_compatible().to_string();
        shop.outside.says("six.test", page_with(&six)).await;
        let check = shop.check().await;
        assert_eq!(
            (&check["ipv6"], &check["ipv6_country"]),
            (&json!(six), &country)
        );
    }
}

/// Sites ask other bases than ours. An address does not move when nobody answers.
#[tokio::test(flavor = "multi_thread")]
async fn a_place_is_where_most_services_believe_it() {
    let shop = shop().await;
    shop.outside.exits_at(CHICAGO.ip).await;
    let west = r#"{ "ip": "198.51.100.1", "country_code": "US", "city": "Denver",
        "timezone": "America/Denver" }"#;
    for service in ["map.test", "atlas.test"] {
        shop.outside.says(service, page_with(west)).await;
    }
    let first = shop.check().await["place"].take();
    assert_eq!(
        (&first["city"], &first["time_zone"], &first["network"]),
        (
            &json!("Denver"),
            &json!("America/Denver"),
            &json!("Example Net")
        )
    );
    for service in ["map.test", "atlas.test"] {
        shop.outside
            .says(service, page_with("too many questions"))
            .await;
    }
    assert_eq!(shop.check().await["place"], first);
}

/// A proxy that changes its address within one time zone is good enough.
#[tokio::test(flavor = "multi_thread")]
async fn addresses_of_one_place_are_one_place() {
    let shop = shop().await;
    shop.outside.exits_at(TOKYO.ip).await;
    shop.outside.says("a.test", page_with("rubbish")).await;
    shop.outside
        .says("b.test", page_with(&OSAKA.ip.to_string()))
        .await;
    shop.runs("fail").await;
    assert!(shop.args().unwrap().contains(r#""timezone":"Asia/Tokyo""#));
}

/// Whether a profile is not opened because sites would see this computer, or might.
fn is_bare(state: &SessionState, sure: bool) -> bool {
    matches!(state, SessionState::Failed(LaunchProblem::Bare { is_sure, .. }) if *is_sure == sure)
}

/// Its program was switched off before the start, and still listens.
#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_that_lets_everything_past_its_server_opens_nothing_unasked() {
    let shop = shop().await;
    shop.core.shows(CHICAGO.ip).await;
    shop.outside.exits_at(CHICAGO.ip).await;
    let state = shop.launch("align").await;
    assert!(is_bare(&state, true), "{state:?}");
    assert_eq!(shop.args(), None, "the browser has started");
    assert_eq!(shop.card().await["last_check"]["bare"], "yes");

    let anyway = json!({ "allow_bare": true });
    let state = shop.launch_with(anyway.clone()).await;
    assert!(matches!(state, SessionState::Running { .. }), "{state:?}");
    shop.close().await;
    // A yes to the real address is for this time only.
    let state = shop.launch("align").await;
    assert!(is_bare(&state, true), "{state:?}");
    let deny = json!({ "db": { "launch.direct_policy": "deny" } });
    ask(&shop.core, "settings_general_set", deny).await;
    let state = shop.launch_with(anyway).await;
    let forbidden = SessionState::Failed(LaunchProblem::DirectForbidden);
    assert_eq!(state, forbidden);

    let ask_again = json!({ "db": { "launch.direct_policy": "ask" } });
    ask(&shop.core, "settings_general_set", ask_again).await;
    shop.outside.exits_at(TOKYO.ip).await;
    shop.runs("align").await;
    shop.close().await;

    // Whoever has said yes is asked about the place as well, and about nothing twice.
    shop.outside.exits_at(CHICAGO.ip).await;
    let state = shop.launch("fail").await;
    assert!(is_bare(&state, true), "{state:?}");
    let state = shop.launch_with(json!({ "allow_bare": true })).await;
    let is_geo = matches!(state, SessionState::Failed(LaunchProblem::Geo(_)));
    assert!(is_geo, "{state:?}");
    shop.runs("align").await;
}

/// What was known of its own address a minute ago is no longer true.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_that_has_come_into_another_network_is_recognized() {
    let shop = shop().await;
    shop.outside.exits_at(BERLIN.ip).await;
    shop.runs("align").await;
    shop.close().await;
    shop.core.shows(BERLIN.ip).await;
    let state = shop.launch("align").await;
    assert!(is_bare(&state, true), "{state:?}");
}

/// Its provider has several addresses for it, and its clock tells of another country.
#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_at_the_provider_of_this_computer_is_asked_about() {
    let shop = shop().await;
    shop.core.shows(OSAKA.ip).await;
    shop.outside.exits_at(TOKYO.ip).await;
    let state = shop.launch("align").await;
    assert!(is_bare(&state, false), "{state:?}");
}

/// The program itself goes by another proxy, so it may not ask for the address of the computer.
#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_in_the_place_of_this_computer_is_asked_about_once() {
    let shop = shop().await;
    let server = proxy(&shop.outside, Kind::Socks5, "", "").await;
    let list = json!({ "text": format!("socks5://{server}") });
    let own = ask(&shop.core, "route_import", list).await["lines"][0]["route_id"].take();
    let way_of_the_program = json!({ "db": { "network.app_route": own } });
    ask(&shop.core, "settings_general_set", way_of_the_program).await;
    // Nobody can tell, but it is far away from here.
    shop.outside.exits_at(CHICAGO.ip).await;
    shop.runs("align").await;
    shop.close().await;

    shop.outside.exits_at(BERLIN.ip).await;
    let state = shop.launch("align").await;
    assert!(is_bare(&state, false), "{state:?}");
    let state = shop
        .launch_with(json!({ "on_geo_mismatch": "align", "allow_bare": true }))
        .await;
    assert!(matches!(state, SessionState::Running { .. }), "{state:?}");
    shop.close().await;
    // Nobody answers for a while, and it is still the same proxy.
    shop.outside
        .names("a.test", (Ipv4Addr::LOCALHOST, 9).into());
    shop.outside
        .names("b.test", (Ipv4Addr::LOCALHOST, 9).into());
    shop.outside
        .names("c.test", (Ipv4Addr::LOCALHOST, 9).into());
    shop.check().await;
    shop.outside.exits_at(BERLIN.ip).await;
    shop.runs("align").await;
    shop.close().await;

    // It has been elsewhere since, so it may have been switched off.
    shop.outside.exits_at(CHICAGO.ip).await;
    shop.runs("align").await;
    shop.close().await;
    shop.outside.exits_at(BERLIN.ip).await;
    let state = shop.launch("align").await;
    assert!(is_bare(&state, false), "{state:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_proxy_the_person_is_asked_first() {
    let shop = shop().await;
    let direct = "00000000-0000-0000-0000-000000000001";
    let patch = json!({ "profile_id": shop.profile, "patch": { "route_id": direct } });
    ask(&shop.core, "profile_update", patch).await;
    assert_eq!(shop.fails("fail").await, LaunchProblem::DirectAsks);
    let allowed = json!({ "profile_id": shop.profile, "patch": { "skip_direct_prompt": true } });
    ask(&shop.core, "profile_update", allowed).await;
    shop.runs("fail").await;
    shop.close().await;

    let deny = json!({ "db": { "launch.direct_policy": "deny" } });
    ask(&shop.core, "settings_general_set", deny).await;
    // Whatever was allowed before.
    assert_eq!(shop.fails("fail").await, LaunchProblem::DirectForbidden);
}

/// Without a proxy sites see the address of this computer, and a VPN changes it.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_proxy_the_profile_takes_the_place_of_the_computer() {
    let shop = shop().await;
    let patch = json!({ "route_id": RouteId::DIRECT, "skip_direct_prompt": true });
    let patch = json!({ "profile_id": shop.profile, "patch": patch });
    ask(&shop.core, "profile_update", patch).await;
    shop.core.computer_is_at(TOKYO.ip).await;
    shop.runs("fail").await;
    let args = shop.args().unwrap();
    let wanted = r#""timezone":"Asia/Tokyo""#;
    assert!(args.contains(wanted), "{args}");
    shop.close().await;

    // The VPN is off, or another one is on.
    shop.core.computer_is_at(CHICAGO.ip).await;
    let LaunchProblem::Geo(question) = shop.fails("fail").await else {
        panic!("no question")
    };
    assert_eq!(question.place.unwrap().country, "US");
    shop.runs("align").await;
    assert!(
        shop.args()
            .unwrap()
            .contains(r#""timezone":"America/Chicago""#)
    );
}

/// Nobody knows where the address is: the clock of Windows is the next best thing.
#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_place_of_the_computer_does_not_stop_anybody() {
    let shop = shop().await;
    let patch = json!({ "route_id": RouteId::DIRECT, "skip_direct_prompt": true });
    let patch = json!({ "profile_id": shop.profile, "patch": patch });
    ask(&shop.core, "profile_update", patch).await;
    // From now on the program knows the computer, and takes a check of a moment ago for a new one.
    shop.runs("fail").await;
    shop.close().await;
    shop.core.computer_is_at(Ipv4Addr::new(9, 9, 9, 9)).await;
    shop.runs("fail").await;
    let args = shop.args().unwrap();
    assert!(args.contains(r#""timezone":"Europe/Berlin""#), "{args}");
    assert!(!args.contains("--fingerprint-webrtc-ip"), "{args}");
    assert!(!args.contains("--disable-quic"), "the datagrams came back");
    shop.close().await;

    // Nobody answers at all. Datagrams might go past a VPN nobody knows of.
    let now = SystemClock.now_ms();
    let nothing = json!({ "checked_at": now, "exit": "unknown", "answers": 0, "datagrams": "no" });
    let nothing = serde_json::from_value(nothing).unwrap();
    let routes = shop.core.store.routes();
    routes.note_check(RouteId::DIRECT, nothing).await.unwrap();
    shop.runs("fail").await;
    let args = shop.args().unwrap();
    assert!(args.contains("--disable-quic"), "{args}");
}

/// A site that hears another address in a call than the one the page comes from takes the proxy
/// for what it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_is_told_the_address_of_a_proxy_unless_it_is_known_to_change() {
    let shop = shop().await;
    shop.outside.exits_at(CHICAGO.ip).await;
    // Nobody answers a datagram.
    shop.outside
        .names("stun.test", (Ipv4Addr::LOCALHOST, 9).into());
    let calls = async || {
        shop.runs("fail").await;
        let args = shop.args().unwrap();
        shop.close().await;
        let of_calls = args.lines().filter(|arg| arg.contains("webrtc"));
        of_calls.map(str::to_owned).collect::<Vec<_>>()
    };
    let [address, block] = [
        "--fingerprint-webrtc-ip=198.51.100.1",
        "--fingerprint-webrtc-udp=block",
    ];
    assert_eq!(calls().await, [address, block]);

    let route: RouteId = serde_json::from_value(shop.route.clone()).unwrap();
    let two_hours_ago = SystemClock.now_ms() - 2 * 60 * 60 * 1000;
    let report = json!({ "checked_at": two_hours_ago, "exit": "known", "ip": OSAKA.ip,
        "datagrams": "no" });
    let report = serde_json::from_value(report).unwrap();
    let routes = shop.core.store.routes();
    routes.note_check(route, report).await.unwrap();
    assert_eq!(calls().await, [block], "it may be another one in a minute");
}

/// Puts the stand-in for a program where the real one would be.
fn put_program(shop: &Shop, program: &EngineId) {
    let index = EngineIndex::parse(TOOLS).unwrap();
    let version = &index.recommended(program).unwrap().version;
    let tools = shop.core.dir.path().join("tools");
    let stand_in = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
    Packages::pretend_installed(&tools, program, version.as_str(), stand_in).unwrap();
}

/// Each profile in Tor comes out elsewhere, and its fingerprint is of that very place.
#[tokio::test(flavor = "multi_thread")]
async fn profiles_in_tor_have_places_of_their_own() {
    const PRINT: &str = "2B280B23E1107BB62ABFC40DDCC8824814F80A72";
    let mut shop = shop().await;
    put_program(&shop, &EngineId::TOR);
    let mut bridges = String::new();
    for entry in [CHICAGO, TOKYO] {
        let exit = Outside::default();
        exit.exits_at(entry.ip).await;
        let exit = proxy(&exit, Kind::Socks5, "", "").await;
        bridges += &[&exit.to_string(), " ", PRINT, "\n"].concat();
    }
    let tor = json!({ "kind": "tor", "bridges": "own" });
    let refused = shop.core.dispatch(ui_env("route_create", tor)).await;
    assert!(
        format!("{refused:?}").contains("tor_no_bridges"),
        "{refused:?}"
    );
    let tor = json!({ "kind": "tor", "bridges": "own", "password": bridges });
    let tor = ask(&shop.core, "route_create", tor).await;
    assert_eq!(
        (&tor["name"], &tor["password"]),
        (&json!("Tor"), &json!("set"))
    );

    let second = json!({ "name": "Second", "engine": "aliasmode", "route_ids": [tor["id"]] });
    let second = ask(&shop.core, "profile_create", second).await["profiles"][0]["id"].take();
    let patch = json!({ "profile_id": shop.profile, "patch": { "route_id": tor["id"] } });
    ask(&shop.core, "profile_update", patch).await;
    let zone = |shop: &Shop| {
        let args = shop.args().unwrap();
        let machine: Value = serde_json::from_str(args.lines().last().unwrap()).unwrap();
        machine["locale"]["timezone"].as_str().unwrap().to_owned()
    };
    shop.runs("fail").await;
    assert_eq!(zone(&shop), "America/Chicago");
    let first = std::mem::replace(&mut shop.profile, second);
    shop.runs("fail").await;
    assert_eq!(zone(&shop), "Asia/Tokyo");

    // The next time it is somebody else, and nobody asks whether that is fine.
    for profile in [shop.profile.clone(), first] {
        let stop = json!({ "profile_ids": [profile], "force": true });
        ask(&shop.core, "profile_stop", stop).await;
    }
    shop.close().await;
    shop.runs("fail").await;
    shop.close().await;
}

/// Nobody gives the program that speaks to the server.
#[tokio::test(flavor = "multi_thread")]
async fn without_its_program_a_vpn_does_not_open_a_profile() {
    let shop = shop().await;
    let key = json!({ "text": "trojan://a@127.0.0.1:9" });
    let route = ask(&shop.core, "route_import", key).await["lines"][0]["route_id"].take();
    let patch = json!({ "profile_id": shop.profile, "patch": { "route_id": route } });
    ask(&shop.core, "profile_update", patch).await;
    let problem = shop.fails("fail").await;
    assert!(
        matches!(problem, LaunchProblem::NoProgram { .. }),
        "{problem:?}"
    );
    let programs = ask(&shop.core, "route_list", json!({})).await["programs"].take();
    assert_eq!(programs[0]["engine"], "xray");
    assert_ne!(programs[0]["state"], "installed");
    assert_eq!(shop.args(), None, "the browser was started");
}

/// An antivirus takes the program away that Tor speaks to its bridges with. Tor itself would only
/// be silent.
#[tokio::test(flavor = "multi_thread")]
async fn tor_is_brought_anew_when_nobody_speaks_to_its_bridges() {
    const BRIDGE: &str = "obfs4 192.0.2.3:80 2B280B23E1107BB62ABFC40DDCC8824814F80A72 cert=a";
    let shop = shop().await;
    put_program(&shop, &EngineId::TOR);
    let tor = json!({ "kind": "tor", "bridges": "own", "password": BRIDGE });
    let tor = ask(&shop.core, "route_create", tor).await;
    let patch = json!({ "profile_id": shop.profile, "patch": { "route_id": tor["id"] } });
    ask(&shop.core, "profile_update", patch).await;
    let missing = LaunchProblem::Proxy {
        hop: 0,
        reason: NetProblem::TransportMissing,
    };
    assert_eq!(shop.fails("fail").await, missing);
    let programs = ask(&shop.core, "route_list", json!({})).await["programs"].take();
    let mut programs = programs.as_array().unwrap().iter();
    let tor = programs.find(|program| program["engine"] == "tor").unwrap();
    assert_ne!(tor["state"], "installed");
}

/// A key of a VPN that is spoken to by Xray.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_goes_through_a_server_of_xray() {
    const ID: &str = "0c5a4c8e-2f6b-4d3a-9e1f-7a8b9c0d1e2f";
    let shop = shop().await;
    let abroad = Outside::default();
    abroad.exits_at(TOKYO.ip).await;
    let server = proxy(&abroad, Kind::Socks5, "", "").await;
    let link = format!("vless://{ID}@{server}?security=tls&sni=www.example.com#Tokyo");
    put_program(&shop, &EngineId::XRAY);
    let key = json!({ "text": link });
    let added = ask(&shop.core, "route_import", key.clone()).await["lines"][0].take();
    assert_eq!(
        (&added["result"], &added["kind"]),
        (&json!("new"), &json!("xray"))
    );
    assert_eq!(
        (&added["protocol"], &added["name"]),
        (&json!("vless"), &json!("Tokyo"))
    );
    assert!(!added.to_string().contains(ID), "the key is shown");
    let route = &added["route_id"];
    let again = ask(&shop.core, "route_import", key).await["lines"][0].take();
    assert_eq!(again["result"], "known");
    let patch = json!({ "profile_id": shop.profile, "patch": { "route_id": route } });
    ask(&shop.core, "profile_update", patch).await;

    shop.runs("fail").await;
    let args = shop.args().unwrap();
    let wanted = r#""timezone":"Asia/Tokyo""#;
    assert!(args.contains(wanted), "{args}");
    // Neither the port of the profile nor that of Xray can be noticed by a page.
    let closed = args
        .lines()
        .find_map(|arg| arg.strip_prefix("--aliasmode-closed-loopback-ports="));
    assert_eq!(closed.unwrap().split(',').count(), 2, "{args}");
    shop.close().await;

    let whole = json!({ "route_id": route, "with_password": true });
    let link = ask(&shop.core, "route_link", whole).await["link"].take();
    assert!(
        link.as_str()
            .unwrap()
            .starts_with(&format!("vless://{ID}@{server}?")),
        "{link}"
    );
    let renamed = json!({ "route_id": route, "name": "Japan" });
    assert_eq!(
        ask(&shop.core, "route_update", renamed).await["name"],
        "Japan"
    );
    let gone = json!({ "route_ids": [route], "reassign_to": shop.route });
    assert_eq!(ask(&shop.core, "route_delete", gone).await["count"], 1);
}

/// What a page must not notice is known at the next start as well.
#[tokio::test(flavor = "multi_thread")]
async fn the_port_of_xray_is_closed_to_pages_after_a_crash_too() {
    let mut shop = shop().await;
    shop.outside.exits_at(CHICAGO.ip).await;
    put_program(&shop, &EngineId::XRAY);
    let server = proxy(&shop.outside, Kind::Socks5, "", "").await;
    let link = "vless://0c5a4c8e-2f6b-4d3a-9e1f-7a8b9c0d1e2f";
    let list = json!({ "text": format!("{link}@{server}?security=tls&sni=www.example.com") });
    let xray = ask(&shop.core, "route_import", list).await["lines"][0]["route_id"].take();
    let patch = json!({ "profile_id": shop.profile, "patch": { "route_id": xray } });
    ask(&shop.core, "profile_update", patch).await;
    shop.runs("fail").await;

    // The first core knows nothing of the second one.
    let TestCore {
        dir,
        keychain,
        core: old,
        ..
    } = shop.core;
    shop.core = core_after(dir, keychain).await;
    while ask(&shop.core, "session_list", json!({})).await[0]["network"] == Value::Null {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let other = json!({ "name": "Other", "engine": "aliasmode", "route_ids": [shop.route] });
    shop.profile = ask(&shop.core, "profile_create", other).await["profiles"][0]["id"].take();
    shop.runs("fail").await;
    let args = shop.args().unwrap();
    let closed = args
        .lines()
        .find_map(|arg| arg.strip_prefix("--aliasmode-closed-loopback-ports="));
    // Those of both profiles and that of Xray.
    assert_eq!(closed.unwrap().split(',').count(), 3, "{args}");
    drop(old);
}

/// The file of a VPN as a provider gives it, and a profile that goes online with it.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_goes_through_the_vpn_of_a_file() {
    let shop = shop().await;
    let abroad = Outside::default();
    abroad.exits_at(TOKYO.ip).await;
    let vpn = vpn(&abroad, None).await;
    let file = json!({ "text": vpn.conf(), "name_prefix": "wg-tokyo" });
    let added = ask(&shop.core, "route_import", file.clone()).await["lines"][0].take();
    assert_eq!(
        (&added["result"], &added["kind"]),
        (&json!("new"), &json!("tunnel"))
    );
    let route = &added["route_id"];
    let card = ask(&shop.core, "route_get", json!({ "route_id": route })).await;
    assert_eq!(
        (&card["name"], &card["password"]),
        (&json!("wg-tokyo"), &json!("set"))
    );
    let text = card.to_string();
    let private = vpn
        .conf()
        .lines()
        .nth(1)
        .unwrap()
        .replace("PrivateKey = ", "");
    assert!(!text.contains(&private), "a key is shown");
    let again = ask(&shop.core, "route_import", file).await["lines"][0].take();
    assert_eq!(again["result"], "known");

    let patch = json!({ "profile_id": shop.profile, "patch": { "route_id": route } });
    ask(&shop.core, "profile_update", patch).await;
    shop.runs("fail").await;
    let args = shop.args().unwrap();
    let wanted = r#""timezone":"Asia/Tokyo""#;
    assert!(args.contains(wanted), "{args}");
    shop.close().await;

    let wrong = json!({ "text": vpn.conf().replace("Endpoint", "Ende") });
    let refused = ask(&shop.core, "route_import", wrong).await["lines"][0].take();
    assert_eq!(
        (&refused["result"], &refused["key"]),
        (&json!("bad_file"), &json!("Endpoint"))
    );
}

/// Some VPN programs only set the proxy of Windows. A profile without a proxy of its own goes
/// where every other browser goes, and takes the place it comes out at.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_proxy_a_profile_follows_the_proxy_of_windows() {
    static WINDOWS: Mutex<Option<String>> = Mutex::new(None);
    let shop = shop_in(core_with_system_proxy(|| WINDOWS.lock().unwrap().clone()).await).await;
    let direct = json!({ "profile_id": shop.profile, "patch": { "route_id": RouteId::DIRECT,
        "skip_direct_prompt": true } });
    ask(&shop.core, "profile_update", direct).await;
    for (entry, zone) in [(CHICAGO, "America/Chicago"), (TOKYO, "Asia/Tokyo")] {
        let abroad = Outside::default();
        abroad.exits_at(entry.ip).await;
        let clash = proxy(&abroad, Kind::Http, "", "").await;
        *WINDOWS.lock().unwrap() = Some(clash.to_string());
        shop.runs("align").await;
        let args = shop.args().unwrap();
        let wanted = format!(r#""timezone":"{zone}""#);
        assert!(args.contains(&wanted), "no {wanted} in {args}");
        shop.close().await;
    }
}
