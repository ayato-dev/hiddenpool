//! What a check finds out, with services of our own instead of those on the internet.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

mod world;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use hp_domain::route::{CheckReport, DatagramCheck, Exit, HopProblem, NetProblem, Protocol};
use hp_net::check::{Depth, Page, Probes, check};
use hp_net::{Route, Target, Unexplored};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};

use world::{Kind, Outside, Spy, hop, named_hop, proxy, through};

const EXIT: &str = "198.51.100.20";

/// A page that always answers `text`.
async fn says(outside: &Outside, name: &str, answer: &'static str) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    outside.names(name, listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = [0; 1024];
                let _ = stream.read(&mut request).await;
                let _ = stream.write_all(answer.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
}

/// A STUN server that tells everybody the same address.
async fn stun(outside: &Outside, name: &str, ip: Ipv4Addr) {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    outside.names(name, socket.local_addr().unwrap());
    tokio::spawn(async move {
        let mut packet = [0; 64];
        while let Ok((20, from)) = socket.recv_from(&mut packet).await {
            let mut answer = vec![1, 1, 0, 12];
            answer.extend(&packet[4..20]);
            // A plain address, as old servers send it.
            answer.extend([0, 1, 0, 8, 0, 1, 0, 80]);
            answer.extend(ip.octets());
            socket.send_to(&answer, from).await.unwrap();
        }
    });
}

fn target(name: &str) -> Target {
    Target {
        host: name.parse().unwrap(),
        port: 80,
    }
}

fn page(name: &str) -> Page {
    Page {
        secure: false,
        target: target(name),
        path: "/".to_owned(),
    }
}

fn probes() -> Probes {
    Probes {
        v4: ["a.test", "b.test", "c.test"].map(page).into(),
        v4_spare: page("spare.test"),
        v6: vec![page("six.test")],
        ping: page("ping.test"),
        stun: vec![target("silent.test"), target("stun.test")],
    }
}

const SHORT: Depth = Depth {
    limit: Duration::from_secs(9),
    pings: 3,
};

async fn checked(route: &Route) -> CheckReport {
    check(route, &probes(), SHORT, 7).await
}

fn ok(ip: &str) -> &'static str {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{ip}\n",
        ip.len() + 1
    )
    .leak()
}

async fn world() -> Outside {
    let outside = Outside::default();
    for name in ["a.test", "b.test"] {
        says(&outside, name, ok(EXIT)).await;
    }
    says(
        &outside,
        "c.test",
        "HTTP/1.1 500 Oh\r\nContent-Length: 0\r\n\r\n",
    )
    .await;
    says(&outside, "six.test", ok("2606:4700::1111")).await;
    says(&outside, "ping.test", "HTTP/1.1 204 No Content\r\n\r\n").await;
    stun(&outside, "stun.test", EXIT.parse().unwrap()).await;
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
    assert!(report.latency_ms.unwrap() < 2000);
    assert!(!spy.seen().iter().any(|seen| seen.starts_with("lookup")));

    // The same services by a way without datagrams.
    let server = proxy(&outside, Kind::Http, "", "").await;
    let report = checked(&through(&spy, vec![hop(Kind::Http, server, "", "")])).await;
    assert_eq!(report.datagrams, DatagramCheck::NotSupported);
    assert!(report.works());
}

#[tokio::test]
async fn datagrams_from_another_address_are_noticed() {
    let outside = world().await;
    let other = Ipv4Addr::new(93, 184, 216, 34);
    stun(&outside, "stun.test", other).await;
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

#[tokio::test]
async fn an_address_needs_two_witnesses() {
    let outside = world().await;
    let server = proxy(&outside, Kind::Http, "", "").await;
    let route = through(&Spy::default(), vec![hop(Kind::Http, server, "", "")]);
    says(&outside, "b.test", ok("198.51.100.21")).await;
    let report = checked(&route).await;
    let seen = ["198.51.100.20", "198.51.100.21"]
        .map(|ip| ip.parse().unwrap())
        .to_vec();
    assert_eq!(report.exit, Exit::Changing { ips: seen });

    // Rubbish is no answer. The spare one decides.
    says(&outside, "b.test", ok("<html>who are you</html>")).await;
    assert_eq!(checked(&route).await.exit, Exit::Unknown { answers: 1 });
    says(&outside, "spare.test", ok(EXIT)).await;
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

#[tokio::test]
async fn what_is_no_proxy_is_said_so() {
    let outside = world().await;
    says(&outside, "ssh.test", "SSH-2.0-OpenSSH_9.9\r\n").await;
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
