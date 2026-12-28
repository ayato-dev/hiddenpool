//! What a check finds out, with services of our own instead of those on the internet.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a broken helper must fail its test"
)]

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hp_domain::route::{CheckReport, DatagramCheck, Exit, HopProblem, NetProblem, Protocol};
use hp_net::check::{Depth, Probes, Services, check, glance};
use hp_net::world::{Kind, Outside, Spy, hop, named_hop, page_with, proxy, straight, through};
use hp_net::{Route, Target, Unexplored};
use tokio::net::TcpListener;

const EXIT: &str = "198.51.100.20";

const SHORT: Depth = Depth {
    limit: Duration::from_secs(9),
    pings: 3,
    datagrams: true,
};

async fn checked(route: &Route) -> CheckReport {
    check(route, &Outside::probes(), SHORT, 7).await
}

async fn world() -> Outside {
    let outside = Outside::default();
    for name in ["a.test", "b.test"] {
        outside.says(name, page_with(EXIT)).await;
    }
    outside
        .says("c.test", "HTTP/1.1 500 Oh\r\nContent-Length: 0\r\n\r\n")
        .await;
    outside.says("six.test", page_with("2606:4700::1111")).await;
    outside
        .says("ping.test", "HTTP/1.1 204 No Content\r\n\r\n")
        .await;
    outside.stun("stun.test", EXIT.parse().unwrap()).await;
    let place = r#"{ "ip": "198.51.100.20", "country_code": "DE", "timezone": "Europe/Berlin" }"#;
    outside.says("atlas.test", page_with(place)).await;
    outside
}

#[tokio::test]
async fn a_good_proxy_is_told_whole() {
    let outside = world().await;
    let server = proxy(&outside, Kind::Socks5, "alice", "secret").await;
    let spy = Spy::default();
    let report = checked(&through(
        &spy,
        vec![hop(Kind::Socks5, server, "alice", "secret")],
    ))
    .await;
    assert_eq!(
        report.exit,
        Exit::Known {
            ip: EXIT.parse().unwrap()
        }
    );
    assert_eq!(report.ipv6, Some("2606:4700::1111".parse().unwrap()));
    assert_eq!(report.datagrams, DatagramCheck::Yes);
    assert_eq!((report.problem, report.checked_at), (None, 7));
    // One of two services has answered.
    let [told] = &report.told[..] else {
        panic!("{:?}", report.told);
    };
    assert_eq!(told.ip.to_string(), EXIT);
    assert_eq!(told.place.time_zone.as_deref(), Some("Europe/Berlin"));
    assert!(report.latency_ms.unwrap() < 2000);
    assert!(!spy.seen().iter().any(|seen| seen.starts_with("lookup")));

    // The same services by a way without datagrams.
    let server = proxy(&outside, Kind::Http, "", "").await;
    let report = checked(&through(&spy, vec![hop(Kind::Http, server, "", "")])).await;
    assert_eq!(report.datagrams, DatagramCheck::NotSupported);
    assert!(report.works());
}

#[tokio::test]
async fn a_glance_asks_one_service_and_no_more() {
    let outside = world().await;
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, server, "", "")]);
    let seen = glance(&route, &Outside::probes(), false, 7).await;
    assert_eq!((seen.ip(), seen.problem), (EXIT.parse().ok(), None));
    assert_eq!(outside.asked().len(), 1);

    let nobody = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let closed = nobody.local_addr().unwrap();
    drop(nobody);
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, closed, "", "")]);
    let seen = glance(&route, &Outside::probes(), false, 7).await;
    let problem = seen.problem.unwrap();
    assert!(problem.problem.is_about_the_proxy(), "{problem:?}");
}

/// It says nothing, and somebody waits to hear whether a profile goes past its proxy.
#[tokio::test]
async fn a_silent_service_does_not_hold_up_a_glance() {
    let outside = world().await;
    let nobody = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    outside.names("a.test", nobody.local_addr().unwrap());
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, server, "", "")]);
    let since = Instant::now();
    let seen = glance(&route, &Outside::probes(), false, 7).await;
    assert_eq!((seen.ip(), seen.problem), (EXIT.parse().ok(), None));
    assert!(since.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn datagrams_from_another_address_are_noticed() {
    let outside = world().await;
    let other = Ipv4Addr::new(93, 184, 216, 34);
    outside.stun("stun.test", other).await;
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, server, "", "")]);
    let report = checked(&route).await;
    assert_eq!(
        report.datagrams,
        DatagramCheck::OtherAddress {
            ip: IpAddr::V4(other)
        }
    );
}

/// Some proxies do not even refuse.
#[tokio::test]
async fn silence_about_datagrams_is_an_answer() {
    let outside = world().await;
    let server = proxy(&outside, Kind::Mute, "alice", "secret").await;
    let hops = vec![hop(Kind::Mute, server, "alice", "secret")];
    let since = Instant::now();
    let report = checked(&through(&Spy::default(), hops)).await;
    assert_eq!(report.ip(), EXIT.parse().ok());
    assert_eq!(report.datagrams, DatagramCheck::No);
    assert!(report.latency_ms.is_some() && !report.told.is_empty());
    assert!(since.elapsed() < Duration::from_secs(5), "somebody waits");
}

/// Whatever takes too long, the rest is told.
#[tokio::test]
async fn an_address_is_not_lost_with_the_rest() {
    let outside = world().await;
    let nobody = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    outside.names("ping.test", nobody.local_addr().unwrap());
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, server, "", "")]);
    let depth = Depth {
        limit: Duration::from_secs(2),
        pings: 1,
        datagrams: true,
    };
    let report = check(&route, &Outside::probes(), depth, 7).await;
    assert_eq!((report.ip(), report.problem), (EXIT.parse().ok(), None));
    assert_eq!(report.datagrams, DatagramCheck::Yes);
    assert_eq!(report.latency_ms, None);
}

#[tokio::test]
async fn an_address_needs_two_witnesses() {
    let outside = world().await;
    let server = proxy(&outside, Kind::Http, "", "").await;
    let route = through(&Spy::default(), vec![hop(Kind::Http, server, "", "")]);
    outside.says("b.test", page_with("198.51.100.21")).await;
    let report = checked(&route).await;
    let seen = ["198.51.100.20", "198.51.100.21"]
        .map(|ip| ip.parse().unwrap())
        .to_vec();
    assert_eq!(report.exit, Exit::Changing { ips: seen });

    // Rubbish is no answer. The spare one decides.
    outside
        .says("b.test", page_with("<html>who are you</html>"))
        .await;
    assert_eq!(checked(&route).await.exit, Exit::Unknown { answers: 1 });
    outside.says("spare.test", page_with(EXIT)).await;
    assert!(matches!(checked(&route).await.exit, Exit::Known { .. }));
}

#[tokio::test]
async fn a_bad_password_is_the_reason_and_not_the_silence() {
    let outside = world().await;
    let server = proxy(&outside, Kind::Socks5, "alice", "secret").await;
    let route = through(
        &Spy::default(),
        vec![hop(Kind::Socks5, server, "alice", "wrong")],
    );
    let report = checked(&route).await;
    assert_eq!(report.exit, Exit::Unknown { answers: 0 });
    let expected = HopProblem {
        hop: 0,
        problem: NetProblem::Rejected,
    };
    assert_eq!((report.problem, report.latency_ms), (Some(expected), None));
    assert_eq!(report.datagrams, DatagramCheck::No);
}

fn unknown(mut hop: hp_domain::route::Hop) -> hp_domain::route::Hop {
    hop.proxy.protocol = Protocol::Unknown;
    hop
}

#[tokio::test]
async fn an_unknown_proxy_is_found_out_even_behind_another() {
    let outside = world().await;
    let first = proxy(&outside, Kind::Socks5, "alice", "secret").await;
    let second = proxy(&outside, Kind::Http, "bob", "word").await;
    outside.names("second.test", second);
    let hops = vec![
        unknown(hop(Kind::Http, first, "alice", "secret")),
        unknown(named_hop(
            Kind::Http,
            "second.test",
            second.port(),
            "bob",
            "word",
        )),
    ];
    let spy = Spy::default();
    let explored = Route::explore(hops, Arc::new(spy.clone())).await.unwrap();
    assert_eq!(explored.found, [(0, Protocol::Socks5), (1, Protocol::Http)]);
    assert!(checked(&explored.route).await.works());
    let own = format!("connect {first}");
    assert!(
        spy.seen().iter().all(|seen| *seen == own),
        "something went past the proxy"
    );
}

/// Whoever adds a chain waits for it.
#[tokio::test]
async fn a_silent_proxy_does_not_keep_the_next_one_unknown_for_ever() {
    let silent = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let first = silent.local_addr().unwrap();
    let hops = vec![
        hop(Kind::Http, first, "", ""),
        unknown(named_hop(Kind::Http, "second.test", 1080, "", "")),
    ];
    let accepts = async {
        let taken = silent.accept().await.unwrap();
        // The clock jumps ahead whenever there is nothing to do.
        tokio::time::pause();
        taken
    };
    let explores = Route::explore(hops, Arc::new(Spy::default()));
    let explores = tokio::time::timeout(Duration::from_secs(30), explores);
    let (explored, _taken) = tokio::join!(explores, accepts);
    let Ok(Err(Unexplored::Problem(problem))) = explored else {
        panic!("{explored:?}");
    };
    assert_eq!(
        (problem.hop, problem.problem),
        (1, NetProblem::ServerSilent)
    );
}

#[tokio::test]
async fn what_is_no_proxy_is_said_so() {
    let outside = world().await;
    outside.says("ssh.test", "SSH-2.0-OpenSSH_9.9\r\n").await;
    let server = outside.find("ssh.test").unwrap();
    let explore = |address| {
        let hops = vec![unknown(hop(Kind::Http, address, "", ""))];
        Route::explore(hops, Arc::new(Spy::default()))
    };
    let problem = |result: Result<_, _>| match result {
        Err(Unexplored::Problem(problem)) => Some(problem.problem),
        _ => None,
    };
    assert_eq!(
        problem(explore(server).await),
        Some(NetProblem::UnknownKind)
    );
    let closed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    assert_eq!(
        problem(explore(closed).await),
        Some(NetProblem::ServerRefused)
    );
}

/// Whoever sees both would know who is behind a profile.
#[test]
fn no_service_sees_a_profile_and_the_address_of_the_computer() {
    let firms = |probes: &Probes| -> HashSet<String> {
        let pages = [&probes.v4, &probes.v6, &probes.places].into_iter();
        let pages = pages.flatten().chain([&probes.v4_spare, &probes.ping]);
        let targets = pages.map(|page| &page.target).chain(&probes.stun);
        // One firm may have several names.
        let firm = |target: &Target| {
            let name = target.host.to_string();
            let mut labels: Vec<_> = name.rsplit('.').take(2).collect();
            labels.reverse();
            labels.join(".")
        };
        targets.map(firm).collect()
    };
    let Services { own, hidden } = Services::default();
    let both = firms(&own);
    let both: Vec<_> = both.intersection(&firms(&hidden)).cloned().collect();
    assert_eq!(both, Vec::<String>::new());
}

/// Whichever way the worker asks, only those services hear of it that may.
#[tokio::test]
async fn a_way_that_shows_the_computer_has_services_of_its_own() {
    let services = Outside::services();
    let outside = Outside::default();
    outside.exits_at(EXIT.parse().unwrap()).await;
    let spy = Spy::default();
    // Datagrams of the straight way would really go out.
    let pages = outside
        .all()
        .into_iter()
        .filter(|name| !name.ends_with("stun.test"));
    for (name, last) in pages.zip(1..) {
        let public = Ipv4Addr::new(93, 184, 216, last).into();
        spy.names(&name, &[public]);
        spy.leads(public, outside.address_of(&name));
    }
    let bare = straight(&spy);
    let report = check(&bare, services.of(&bare), SHORT, 7).await;
    assert_eq!(report.ip(), EXIT.parse().ok());
    let seen = spy.seen();
    let mut asked = seen.iter().filter_map(|seen| seen.strip_prefix("lookup "));
    assert!(asked.all(|name| name.starts_with("own-")), "{seen:?}");

    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let hidden = through(&spy, vec![hop(Kind::Socks5, server, "", "")]);
    let report = check(&hidden, services.of(&hidden), SHORT, 7).await;
    assert!(report.works());
    let asked = outside.asked();
    assert!(
        !asked.iter().any(|name| name.starts_with("own-")),
        "{asked:?}"
    );
}
