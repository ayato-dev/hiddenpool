//! A way through another program of this computer, which can be switched off by one press.

#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use hp_domain::route::NetProblem;
use hp_net::check::Probes;
use hp_net::{Entrance, Route};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::time::{sleep, timeout};

use hp_net::world::{
    Kind, Outside, SITE, Spy, Teller, ask, browse, hop, limits, named_hop, proxy, talk, through,
};

const SHORT: Duration = Duration::from_millis(300);
const SOON: Duration = Duration::from_secs(5);
const SERVER: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 1);
const OURS: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 7);

/// An entrance with a tripwire, tied to the service of this name.
fn watched(route: Arc<Route>, name: &str) -> Entrance {
    let probes = Outside::probes();
    let mut v4 = probes.v4.clone();
    v4.truncate(1);
    v4[0].target.host = name.parse().unwrap();
    let listener = hp_platform::net::listen_on_loopback(0).unwrap();
    let probes = Probes { v4, ..probes };
    Entrance::open(listener, route, true, &probes, limits(), false).unwrap()
}

/// A profile behind a program such as Happ.
async fn client() -> (Outside, Teller, Entrance) {
    let outside = Outside::with_a_site().await;
    let teller = Teller::at(&outside, "a.test", SERVER).await;
    let socks = proxy(&outside, Kind::Socks5, "", "").await;
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, socks, "", "")]);
    let entrance = watched(route, "a.test");
    timeout(SOON, teller.is_held()).await.unwrap();
    // It is held a moment before its first answer is read.
    sleep(Duration::from_millis(50)).await;
    outside.asked();
    (outside, teller, entrance)
}

async fn opens(entrance: &Entrance) -> TcpStream {
    let site = timeout(SOON, browse(entrance, SITE, 80)).await;
    let mut site = site.unwrap().unwrap();
    talk(&mut site, b"hello").await;
    site
}

#[tokio::test]
async fn nothing_goes_past_a_program_that_was_switched_off() {
    let (outside, teller, entrance) = client().await;
    let mut before = opens(&entrance).await;
    let request = [5, 3, 0, 1, 0, 0, 0, 0, 0, 0];
    let (_control, port) = ask(entrance.port(), &request).await.unwrap();
    let radio = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    radio.connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
    outside.asked();

    teller.switches(OURS);
    sleep(Duration::from_millis(50)).await;
    let late = timeout(SHORT, browse(&entrance, SITE, 80)).await;
    assert!(late.is_err(), "it waits");
    let packet = [&[0, 0, 0, 3, 9], SITE.as_bytes(), &[0, 80], b"where am I"].concat();
    radio.send(&packet).await.unwrap();
    let heard = timeout(SHORT, radio.recv(&mut [0; 64])).await;
    assert!(heard.is_err(), "a datagram went out");
    assert!(!outside.asked().iter().any(|name| name == SITE));
    // What is open goes by the old way, or breaks with it.
    talk(&mut before, b"still here").await;
    sleep(Duration::from_secs(1)).await;
    let trouble = entrance.trouble().unwrap().problem;
    assert_eq!(trouble, NetProblem::HungUp, "the application hears of it");

    // It has looked, and lets the pages go on.
    entrance.shut(false);
    assert_eq!(entrance.trouble(), None);
    opens(&entrance).await;
}

#[tokio::test]
async fn a_service_that_hangs_up_is_no_news() {
    let (_outside, teller, entrance) = client().await;
    for _ in 0..2 {
        teller.switches(SERVER);
        opens(&entrance).await;
        timeout(SOON, teller.is_held()).await.unwrap();
    }
    assert_eq!(entrance.trouble(), None);
}

/// Its port is closed: nobody knows more than that until it listens again.
#[tokio::test]
async fn a_program_that_is_gone_is_waited_for() {
    let outside = Outside::with_a_site().await;
    let teller = Teller::at(&outside, "a.test", SERVER).await;
    let socks = proxy(&outside, Kind::Socks5, "", "").await;
    let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = door.local_addr().unwrap();
    let leads = |door: TcpListener| {
        tokio::spawn(async move {
            let mut open = tokio::task::JoinSet::new();
            while let Ok((mut stream, _)) = door.accept().await {
                open.spawn(async move {
                    let mut server = TcpStream::connect(socks).await.unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut stream, &mut server).await;
                });
            }
        })
    };
    let program = leads(door);
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, address, "", "")]);
    let entrance = watched(route, "a.test");
    timeout(SOON, teller.is_held()).await.unwrap();
    opens(&entrance).await;

    program.abort();
    let _ = program.await;
    sleep(Duration::from_millis(1100)).await;
    assert_eq!(entrance.trouble().unwrap().problem, NetProblem::HungUp);
    let door = TcpListener::bind(address).await.unwrap();
    leads(door);
    opens(&entrance).await;
    assert_eq!(entrance.trouble(), None, "the same address as before");
}

#[tokio::test]
async fn services_that_never_stay_do_not_stop_the_pages() {
    let outside = Outside::with_a_site().await;
    outside.exits_at(SERVER).await;
    let socks = proxy(&outside, Kind::Socks5, "", "").await;
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, socks, "", "")]);
    let entrance = watched(route, "a.test");
    for _ in 0..5 {
        opens(&entrance).await;
        sleep(Duration::from_millis(50)).await;
    }
    let asked = outside.asked();
    let asked = asked.iter().filter(|name| *name == "a.test").count();
    assert!((1..=4).contains(&asked), "it asks and asks: {asked}");
}

/// A proxy far away has no other way out, and nobody asks anything on its account.
#[tokio::test]
async fn a_proxy_somewhere_else_needs_no_tripwire() {
    let outside = Outside::with_a_site().await;
    Teller::at(&outside, "a.test", SERVER).await;
    let socks = proxy(&outside, Kind::Socks5, "", "").await;
    let spy = Spy::default();
    spy.names("proxy.test", &[socks.ip()]);
    let far = named_hop(Kind::Socks5, "proxy.test", socks.port(), "", "");
    let entrance = watched(through(&spy, vec![far]), "a.test");
    opens(&entrance).await;
    sleep(SHORT).await;
    assert_eq!(outside.asked(), [SITE]);
}
