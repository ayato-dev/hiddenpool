//! A way through another program of this computer, which can be switched off by one press.

#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use hp_domain::route::NetProblem;
use hp_net::check::Probes;
use hp_net::{Entrance, Opening, Route};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::time::{sleep, timeout};

use hp_net::world::{
    Kind, NAME_SERVICES, Outside, PUBLIC, SITE, Spy, Teller, ask, browse, hop, limits, named_hop,
    proxy, talk, through,
};

const SHORT: Duration = Duration::from_millis(300);
const SOON: Duration = Duration::from_secs(5);
const SERVER: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 1);
const OURS: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 7);

/// An entrance with a tripwire, tied to the service of this name, for a way that is known to come
/// out at `approved`.
fn watched(route: Arc<Route>, name: &str, approved: Option<Ipv4Addr>) -> Entrance {
    let probes = Outside::probes();
    let mut v4 = probes.v4.clone();
    v4.truncate(1);
    v4[0].target.host = name.parse().unwrap();
    let listener = hp_platform::net::listen_on_loopback(0).unwrap();
    let probes = Probes { v4, ..probes };
    let opening = Opening {
        datagrams: true,
        is_shut: false,
        approved: approved.map(Into::into),
    };
    Entrance::open(listener, route, opening, &probes, limits()).unwrap()
}

/// A profile behind a program such as Happ.
async fn client() -> (Outside, Teller, Entrance) {
    let outside = Outside::with_a_site().await;
    let teller = Teller::at(&outside, "a.test", SERVER).await;
    let socks = proxy(&outside, Kind::Socks5, "", "").await;
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, socks, "", "")]);
    let entrance = watched(route, "a.test", Some(SERVER));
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
    sleep(Duration::from_millis(1100)).await;
    let request = [5, 3, 0, 1, 0, 0, 0, 0, 0, 0];
    let (_control, port) = ask(entrance.port(), &request).await.unwrap();
    let radio = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    radio.connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
    outside.asked();

    let early = entrance.look();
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

    // Looks that have begun before tell of the way as it was.
    early.done();
    entrance.open_again(Some(OURS.into()));
    let late = timeout(SHORT, browse(&entrance, SITE, 80)).await;
    assert!(late.is_err(), "it still waits");
    // It has looked, and lets the pages go on.
    entrance.look().done();
    entrance.open_again(Some(OURS.into()));
    assert_eq!(entrance.trouble(), None);
    opens(&entrance).await;
}

/// The program has changed its mind a moment before anybody could notice.
#[tokio::test]
async fn what_was_opened_right_before_a_hold_ends() {
    let (_outside, teller, entrance) = client().await;
    let mut new = opens(&entrance).await;
    teller.switches(OURS);
    let ended = timeout(SHORT, new.read(&mut [0; 8])).await;
    assert_eq!(ended.unwrap().unwrap_or_default(), 0);
}

/// A site that has not answered yet must not hear from this computer after the hold either.
#[tokio::test]
async fn what_is_still_being_opened_is_given_up_with_the_hold() {
    let outside = Outside::with_a_site().await;
    let teller = Teller::at(&outside, "a.test", SERVER).await;
    let told = outside.address_of("a.test");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let client = listener.local_addr().unwrap();
    let (asks, mut asked) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (mut browser, _) = listener.accept().await.unwrap();
            let asks = asks.clone();
            tokio::spawn(async move {
                browser.read_exact(&mut [0; 3]).await.unwrap();
                browser.write_all(&[5, 0]).await.unwrap();
                let mut request = [0; 64];
                let length = browser.read(&mut request).await.unwrap();
                if request[..length].windows(6).any(|part| part == b"a.test") {
                    let mut site = TcpStream::connect(told).await.unwrap();
                    let done = [5, 0, 0, 1, 0, 0, 0, 0, 0, 0];
                    browser.write_all(&done).await.unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut browser, &mut site).await;
                } else if request[..length]
                    .windows(SITE.len())
                    .any(|part| part == SITE.as_bytes())
                {
                    asks.send(true).unwrap();
                    let _ = browser.read(&mut request).await;
                    asks.send(false).unwrap();
                }
            });
        }
    });
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, client, "", "")]);
    let entrance = watched(route, "a.test", Some(SERVER));
    timeout(SOON, teller.is_held()).await.unwrap();
    sleep(Duration::from_millis(50)).await;
    let page = browse(&entrance, SITE, 80);
    let given_up = async {
        assert_eq!(asked.recv().await, Some(true));
        teller.switches(OURS);
        assert_eq!(asked.recv().await, Some(false));
        assert!(timeout(SHORT, asked.recv()).await.is_err(), "it waits");
    };
    tokio::select! {
        page = page => panic!("nobody has answered: {page:?}"),
        given_up = timeout(SOON, given_up) => given_up.unwrap(),
    }
}

/// The program goes through its server again, but does not end what goes past it.
#[tokio::test]
async fn a_connection_that_stays_past_the_server_makes_its_address_no_good_one() {
    let (_outside, teller, entrance) = client().await;
    teller.switches(OURS);
    sleep(Duration::from_millis(50)).await;
    timeout(SOON, teller.is_held()).await.unwrap();
    let late = timeout(SHORT, browse(&entrance, SITE, 80)).await;
    assert!(late.is_err(), "it waits");

    teller.shows(SERVER);
    entrance.look().done();
    entrance.open_again(Some(SERVER.into()));
    opens(&entrance).await;

    teller.switches(OURS);
    sleep(Duration::from_millis(50)).await;
    let late = timeout(Duration::from_secs(2), browse(&entrance, SITE, 80)).await;
    assert!(late.is_err(), "it waits again");
}

/// It was switched off between the check of the way and its first page.
#[tokio::test]
async fn nothing_goes_out_before_the_way_has_shown_the_address_it_was_checked_with() {
    for (kind, comes_out_at) in [(Some(Kind::Socks5), OURS), (None, OURS), (None, SERVER)] {
        let outside = Outside::with_a_site().await;
        let _teller = Teller::at(&outside, "a.test", comes_out_at).await;
        let spy = Spy::default();
        let route = if let Some(kind) = kind {
            let client = proxy(&outside, kind, "", "").await;
            through(&spy, vec![hop(kind, client, "", "")])
        } else {
            let service = Ipv4Addr::new(93, 184, 216, 35).into();
            for (name, address) in [("a.test", service), (SITE, PUBLIC)] {
                spy.names(name, &[address]);
                spy.leads(address, outside.address_of(name));
            }
            Arc::new(Route::direct(Arc::new(spy.clone())))
        };
        let entrance = watched(route, "a.test", Some(SERVER));
        if comes_out_at == SERVER {
            opens(&entrance).await;
            continue;
        }
        let early = timeout(Duration::from_secs(1), browse(&entrance, SITE, 80)).await;
        assert!(early.is_err(), "{kind:?}: it waits");
        let asked = [outside.asked(), spy.seen()].concat();
        assert!(!asked.iter().any(|asked| asked.contains(SITE)), "{kind:?}");
        // The person knows, and goes on from there.
        entrance.look().done();
        entrance.open_again(Some(OURS.into()));
        opens(&entrance).await;
    }
}

/// They are asked about the names of pages. Whoever watches the way would come too late with them.
#[tokio::test]
async fn the_wire_does_not_wait_for_the_services_that_tell_names() {
    let outside = Outside::with_a_site().await;
    let silent = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    for service in NAME_SERVICES {
        outside.names(service, silent.local_addr().unwrap());
    }
    let teller = Teller::at(&outside, "a.test", SERVER).await;
    let socks = proxy(&outside, Kind::Socks5, "", "").await;
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, socks, "", "")]);
    let _entrance = watched(route, "a.test", Some(SERVER));
    let tied = timeout(Duration::from_secs(1), teller.is_held()).await;
    assert!(tied.is_ok(), "it waits for them");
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
    let entrance = watched(route, "a.test", None);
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
    let entrance = watched(route, "a.test", Some(SERVER));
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
    let entrance = watched(through(&spy, vec![far]), "a.test", Some(OURS));
    opens(&entrance).await;
    sleep(SHORT).await;
    assert_eq!(outside.asked(), [SITE]);
}
