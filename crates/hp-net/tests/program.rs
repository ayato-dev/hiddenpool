//! Profiles behind a program next to the network process.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a broken helper must fail its test"
)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use hp_domain::route::tor::{Bridges, Tor};
use hp_domain::route::xray::{Server, ServerKeys};
use hp_domain::route::{Line, Listed, NetProblem, Protocol, Way, parse_line};
use hp_net::world::{BRIEF, Kind, Outside, REFUSED, SITE, Spy, browse, entrance, proxy, talk};
use hp_net::{Route, Target};
use uuid::Uuid;

const XRAY: &str = env!("CARGO_BIN_EXE_fake-xray");

fn server(link: &str) -> (Box<Server>, ServerKeys) {
    match parse_line(link, &Protocol::Unknown) {
        Line::Other(Listed {
            way: Way::Xray(server),
            password,
            ..
        }) => (server, ServerKeys::read(password.expose())),
        other => panic!("{link}: {other:?}"),
    }
}

async fn start(program: &str, link: &str, spy: &Spy) -> Result<Arc<Route>, NetProblem> {
    let (server, keys) = server(link);
    let dialer = Arc::new(spy.clone());
    let route = Route::xray(Path::new(program), &[], &server, &keys, dialer);
    route.await.map(Arc::new)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_opens_through_the_program_and_nothing_goes_past_it() {
    let outside = Outside::with_a_site().await;
    let behind = proxy(&outside, Kind::Socks5, "", "").await;
    let spy = Spy::default();
    let route = start(XRAY, &format!("trojan://a@{behind}"), &spy)
        .await
        .unwrap();
    let door = entrance(&route);
    let mut site = browse(&door, SITE, 80).await.unwrap();
    talk(&mut site, b"hello through the program").await;
    assert_eq!(outside.asked(), [SITE]);
    let seen = spy.seen();
    assert_eq!(seen.len(), 1, "something went past the program: {seen:?}");
    assert!(seen[0].starts_with("connect 127.0.0.1:"), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_does_not_work_is_told_about() {
    let spy = Spy::default();
    let link = "trojan://a@127.0.0.1:9";
    let missing = start("C:/there/is/no/xray.exe", link, &spy).await;
    assert_eq!(missing.unwrap_err(), NetProblem::ProgramMissing);
    let refused = start(XRAY, &format!("trojan://{REFUSED}@127.0.0.1:9"), &spy).await;
    assert_eq!(refused.unwrap_err(), NetProblem::ProgramFailed);
    assert_eq!(spy.seen().len(), 0);
}

/// A browser whose entrance is down for a moment finds it again where it was.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_takes_no_port_of_a_browser() {
    let (server, keys) = server("trojan://a@127.0.0.1:9");
    let all: Vec<u16> = (1..=u16::MAX).collect();
    let dialer = Arc::new(Spy::default());
    let route = Route::xray(Path::new(XRAY), &all, &server, &keys, dialer).await;
    assert_eq!(route.unwrap_err(), NetProblem::ProgramFailed);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_program_nothing_goes_anywhere() {
    let outside = Outside::with_a_site().await;
    let behind = proxy(&outside, Kind::Socks5, "", "").await;
    let spy = Spy::default();
    let link = format!("trojan://{BRIEF}@{behind}");
    let route = start(XRAY, &link, &spy).await.unwrap();
    assert!(!route.has_fallen());
    while !route.has_fallen() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(browse(&entrance(&route), SITE, 80).await.unwrap_err(), 1);
    assert_eq!(outside.asked().len(), 0);
}

/// Two profiles on one route have nothing in common that a site could see.
#[tokio::test(flavor = "multi_thread")]
async fn in_tor_every_entrance_has_an_address_of_its_own() {
    const PRINT: &str = "2B280B23E1107BB62ABFC40DDCC8824814F80A72";
    let worlds = [Outside::with_a_site().await, Outside::with_a_site().await];
    let mut bridges = String::new();
    for world in &worlds {
        world.names("site.onion", world.address_of(SITE));
        let exit = proxy(world, Kind::Socks5, "", "").await;
        bridges += &[&exit.to_string(), " ", PRINT, "\n"].concat();
    }
    let tor = Tor {
        country: None,
        bridges: Bridges::Own,
    };
    let folder = tempfile::tempdir().unwrap();
    let spy = Spy::default();
    let dialer = Arc::new(spy.clone());
    let route = Route::tor(Path::new(XRAY), &[], folder.path(), &tor, &bridges, dialer).await;
    let route = Arc::new(route.unwrap());
    assert!(!route.carries_datagrams());
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    let doors = ids.map(|id| entrance(&Arc::clone(&route).apart(id)));
    for (door, world) in doors.iter().zip(&worlds) {
        for _ in 0..2 {
            let mut site = browse(door, "site.onion", 80).await.unwrap();
            talk(&mut site, b"hello from inside").await;
        }
        assert_eq!(world.asked(), ["site.onion", "site.onion"]);
    }
    // The check that comes before a profile goes by the circuits the profile will have.
    let checked = Arc::clone(&route).apart(ids[1]);
    let site = Target {
        host: SITE.parse().unwrap(),
        port: 80,
    };
    checked.connect(&site).await.unwrap();
    assert_eq!(worlds[1].asked(), [SITE]);
    // Elsewhere nobody is asked about such a site.
    let server = proxy(&worlds[0], Kind::Socks5, "", "").await;
    let plain = start(XRAY, &format!("trojan://a@{server}"), &spy)
        .await
        .unwrap();
    let refused = browse(&entrance(&plain), "site.onion", 80).await;
    assert_eq!(refused.unwrap_err(), 2);
}
