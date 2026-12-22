//! Profiles behind a program next to the network process.
#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a broken helper must fail its test"
)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use hp_domain::route::xray::{Server, ServerKeys};
use hp_domain::route::{Line, Listed, NetProblem, Protocol, Way, parse_line};
use hp_net::Route;
use hp_net::world::{BRIEF, Kind, Outside, REFUSED, SITE, Spy, browse, entrance, proxy, talk};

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
    let route = Route::xray(Path::new(program), &server, &keys, Arc::new(spy.clone()));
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
