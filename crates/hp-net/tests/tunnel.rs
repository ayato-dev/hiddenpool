//! Profiles behind a VPN: a server on this computer with a small internet behind it.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use hp_domain::route::tunnel::{Kind, Mask, Peer, PublicKey, Tunnel, TunnelKeys};
use hp_domain::route::{DatagramCheck, Exit, NetProblem};
use hp_net::check::{Depth, check};
use hp_net::world::{Outside, SITE, Spy, Vpn, browse, entrance, talk, vpn};
use hp_net::{Route, Target};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::timeout;

async fn through(vpn: &Vpn, spy: &Spy) -> Arc<Route> {
    let dialer = Arc::new(spy.clone());
    let route = Route::tunnel(vpn.written.clone(), &vpn.keys(), dialer).await;
    Arc::new(route.unwrap())
}

fn masks() -> [Mask; 2] {
    let first = Mask {
        junk_count: 4,
        junk_least: 40,
        junk_most: 70,
        padding: [52, 94, 0, 0],
        kinds: [11, 12, 13, 14].map(|number| Kind(number, number)),
        signatures: Vec::new(),
    };
    let second = Mask {
        padding: [15, 100, 32, 16],
        kinds: [
            Kind(100_000, 199_999),
            Kind(200_000, 299_999),
            Kind(300_000, 399_999),
            Kind(400_000, u32::MAX),
        ],
        signatures: vec!["<b 0xc600000001><r 64><t>".parse().unwrap()],
        ..first.clone()
    };
    [first, second]
}

/// The names and the connections stay in the tunnel, in plain clothes and in both disguises.
#[tokio::test(flavor = "multi_thread")]
async fn a_site_opens_through_the_tunnel_and_nothing_goes_past_it() {
    let [first, second] = masks();
    for mask in [None, Some(first), Some(second)] {
        let outside = Outside::with_a_site().await;
        let vpn = vpn(&outside, mask).await;
        let spy = Spy::default();
        let route = through(&vpn, &spy).await;
        let entrance = entrance(&route);
        let mut site = browse(&entrance, SITE, 80).await.unwrap();
        talk(&mut site, b"hello through the tunnel").await;
        assert_eq!(spy.seen(), ["datagrams 127.0.0.1"], "something went past");

        assert_eq!(browse(&entrance, "nobody.test", 80).await.unwrap_err(), 4);
        for closed in ["127.0.0.1", "localhost"] {
            assert_eq!(
                browse(&entrance, closed, 80).await.unwrap_err(),
                2,
                "{closed}"
            );
        }
        let neighbour = browse(&entrance, "10.66.0.1", 80);
        let answer = timeout(Duration::from_millis(300), neighbour).await;
        assert!(answer.is_err(), "{answer:?}");
    }
}

/// Whether there is such a site nobody knows then.
#[tokio::test(flavor = "multi_thread")]
async fn silent_servers_of_names_are_no_missing_site() {
    let outside = Outside::with_a_site().await;
    let mut vpn = vpn(&outside, None).await;
    vpn.written.dns = vec![Ipv4Addr::new(10, 66, 0, 9).into()];
    let route = through(&vpn, &Spy::default()).await;
    assert_eq!(browse(&entrance(&route), SITE, 80).await.unwrap_err(), 6);
}

/// One of two servers has moved, and the sites behind the other one do not wait for that.
#[tokio::test]
async fn a_server_that_is_silent_is_looked_up_again_beside_a_good_one() {
    let outside = Outside::with_a_site().await;
    let mut vpn = vpn(&outside, None).await;
    let good = vpn.written.peers[0].clone();
    vpn.written.peers.push(Peer {
        public_key: PublicKey([9; 32]),
        host: "second.test".parse().unwrap(),
        allowed: vec!["12.0.0.0/8".parse().unwrap()],
        ..good
    });
    let spy = Spy::default();
    spy.names("second.test", &[Ipv4Addr::LOCALHOST.into()]);
    let route = through(&vpn, &spy).await;
    let entrance = entrance(&route);
    let mut site = browse(&entrance, SITE, 80).await.unwrap();
    spy.seen();
    spy.keeps_silent_about("second.test");
    // The clock jumps ahead whenever there is nothing to do.
    tokio::time::pause();
    tokio::time::sleep(Duration::from_secs(130)).await;
    tokio::time::resume();
    assert_eq!(spy.seen(), ["lookup second.test"]);
    let answered = tokio::time::timeout(Duration::from_secs(2), talk(&mut site, b"hello"));
    answered.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_large_file_arrives_whole() {
    const SIZE: usize = 32 * 1024 * 1024;
    let outside = Outside::with_a_site().await;
    let vpn = vpn(&outside, None).await;
    let route = through(&vpn, &Spy::default()).await;
    let site = Target {
        host: SITE.parse().unwrap(),
        port: 80,
    };
    let (mut read, mut write) = tokio::io::split(route.connect(&site).await.unwrap());
    let sent: Vec<u8> = (0..=250_u8).cycle().step_by(7).take(SIZE).collect();
    let copy = sent.clone();
    let since = Instant::now();
    let sending = tokio::spawn(async move {
        write.write_all(&copy).await.unwrap();
        write
    });
    let mut arrived = vec![0; SIZE];
    read.read_exact(&mut arrived).await.unwrap();
    assert!(arrived == sent, "the file has changed on the way");
    drop(sending.await.unwrap());
    println!(
        "{} MB both ways in {:?}",
        2 * SIZE / 1_000_000,
        since.elapsed()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_check_sees_the_exit_of_the_tunnel() {
    let outside = Outside::default();
    let exit = Ipv4Addr::new(198, 51, 100, 7);
    outside.exits_at(exit).await;
    let vpn = vpn(&outside, None).await;
    let route = through(&vpn, &Spy::default()).await;
    let report = check(&route, &Outside::probes(), Depth::FULL, 0).await;
    assert_eq!(report.exit, Exit::Known { ip: exit.into() }, "{report:?}");
    assert_eq!(report.datagrams, DatagramCheck::Yes);
    assert_eq!(report.problem, None);
}

/// A wrong key and a wrong disguise look the same: the server says nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_does_not_know_us_is_silent() {
    let outside = Outside::with_a_site().await;
    let [first, second] = masks();
    let (one, other) = (vpn(&outside, None).await, vpn(&outside, None).await);
    let mut dressed = vpn(&outside, Some(first)).await;
    dressed.written.mask = Some(second);
    let refused = async |written: &Tunnel, keys: TunnelKeys| {
        let route = Route::tunnel(written.clone(), &keys, Arc::new(Spy::default())).await;
        route.unwrap_err()
    };
    let (wrong_key, wrong_mask) = tokio::join!(
        refused(&one.written, other.keys()),
        refused(&dressed.written, dressed.keys())
    );
    assert_eq!(wrong_key, NetProblem::ServerSilent);
    assert_eq!(wrong_mask, NetProblem::ServerSilent);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_outside_the_tunnel_is_nowhere() {
    let outside = Outside::with_a_site().await;
    let mut vpn = vpn(&outside, None).await;
    vpn.written.peers[0].allowed = vec![
        "10.66.0.0/24".parse().unwrap(),
        "11.0.0.0/8".parse().unwrap(),
    ];
    let spy = Spy::default();
    let route = through(&vpn, &spy).await;
    let entrance = entrance(&route);
    talk(&mut browse(&entrance, SITE, 80).await.unwrap(), b"inside").await;
    assert_eq!(browse(&entrance, "1.1.1.1", 80).await.unwrap_err(), 3);
    assert_eq!(
        browse(&entrance, "2606:4700::1111", 80).await.unwrap_err(),
        3
    );
    assert_eq!(spy.seen(), ["datagrams 127.0.0.1"]);
}

/// Its IPv6 comes out in another country than the rest.
#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_goes_without_ipv6_when_that_is_wanted() {
    let outside = Outside::with_a_site().await;
    let mut vpn = vpn(&outside, None).await;
    vpn.written.addresses.push("fd66::2/128".parse().unwrap());
    vpn.written.peers[0].allowed.push("::/0".parse().unwrap());
    let route = through(&vpn, &Spy::default()).await;
    let six = "2606:4700::1111";
    let waits = timeout(
        Duration::from_millis(300),
        browse(&entrance(&route), six, 80),
    )
    .await;
    assert!(waits.is_err(), "it goes there: {waits:?}");
    let entrance = entrance(&route.without_ipv6());
    assert_eq!(browse(&entrance, six, 80).await.unwrap_err(), 3);
    talk(&mut browse(&entrance, SITE, 80).await.unwrap(), b"hello").await;
}

/// K1 for a VPN: a server that is gone leaves the browser without a network.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_server_does_not_let_anything_out() {
    let outside = Outside::with_a_site().await;
    let vpn = vpn(&outside, None).await;
    let spy = Spy::default();
    let route = through(&vpn, &spy).await;
    let entrance = entrance(&route);
    let mut site = browse(&entrance, SITE, 80).await.unwrap();
    talk(&mut site, b"before").await;
    drop(vpn);
    site.write_all(b"after").await.unwrap();
    let mut answer = [0; 5];
    let answered = tokio::time::timeout(Duration::from_secs(2), site.read_exact(&mut answer));
    assert!(answered.await.is_err(), "somebody has answered");
    let next = tokio::time::timeout(Duration::from_secs(3), browse(&entrance, SITE, 81)).await;
    assert!(!matches!(next, Ok(Ok(_))), "another way was found");
    assert_eq!(spy.seen(), ["datagrams 127.0.0.1"]);
}
