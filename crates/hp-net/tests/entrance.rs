//! The entrance itself: whom it lets in, where it lets go, what it counts.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a broken helper must fail its test"
)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use hp_domain::host::NAMELESS;
use hp_domain::route::{Cipher, NetProblem};
use hp_net::{Counts, Entrance, Opening};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};

use hp_net::world::{
    KEY, Kind, Outside, PUBLIC, SITE, Spy, ask, browse, echo, entrance, entrance_with, hop, limits,
    named_hop, proxy, straight, talk, through,
};

const SHORT: Duration = Duration::from_millis(200);

/// K11: this computer and the home network are closed, whatever the way and the spelling.
#[tokio::test]
async fn a_page_cannot_reach_this_computer_or_its_neighbours() {
    let outside = Outside::with_a_site().await;
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let spy = Spy::default();
    let direct = straight(&spy);
    let proxied = through(&spy, vec![hop(Kind::Socks5, server, "", "")]);
    for route in [direct, proxied] {
        let entrance = entrance(&route);
        for name in [
            "127.0.0.1",
            "localhost",
            "LocalHost.",
            "a.localhost",
            "2130706433",
            "0x7f.1",
            "169.254.169.254",
            "::1",
            "::ffff:127.0.0.1",
            "router.local",
            "abcdef.onion",
        ] {
            assert_eq!(
                browse(&entrance, name, server.port()).await.unwrap_err(),
                2,
                "{name}"
            );
        }
        // A device without a proxy hears nothing from there, and so does a page.
        for name in ["192.168.0.1", "10.0.0.1", "203.0.113.1", "::ffff:10.0.0.1"] {
            let answer = timeout(SHORT, browse(&entrance, name, server.port())).await;
            assert!(answer.is_err(), "{name}: {answer:?}");
        }
        let gives_up = async {
            sleep(SHORT).await;
            // The clock jumps ahead whenever there is nothing to do.
            tokio::time::pause();
        };
        let (answer, ()) = tokio::join!(browse(&entrance, "10.0.0.1", 80), gives_up);
        tokio::time::resume();
        assert_eq!(answer.unwrap_err(), 6);
        assert_eq!(entrance.trouble(), None, "it is no news of the proxy");
    }
    assert_eq!(spy.seen(), Vec::<String>::new());
    assert_eq!(outside.asked(), Vec::<String>::new());
}

/// A public name that leads home is as closed as the address itself.
#[tokio::test]
async fn a_name_that_leads_home_is_closed_on_the_straight_way() {
    let home = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1));
    let spy = Spy::default();
    spy.names("rebind.test", &[Ipv4Addr::LOCALHOST.into()]);
    spy.names("router.test", &[Ipv4Addr::LOCALHOST.into(), home]);
    spy.names("mixed.test", &[home, PUBLIC]);
    spy.leads(PUBLIC, echo().await);
    let entrance = entrance(&straight(&spy));

    assert_eq!(browse(&entrance, "rebind.test", 80).await.unwrap_err(), 2);
    let answer = timeout(SHORT, browse(&entrance, "router.test", 80)).await;
    assert!(answer.is_err(), "it looks closed: {answer:?}");
    assert_eq!(spy.seen(), ["lookup rebind.test", "lookup router.test"]);
    talk(
        &mut browse(&entrance, "mixed.test", 80).await.unwrap(),
        b"hello",
    )
    .await;
    assert_eq!(
        spy.seen(),
        ["lookup mixed.test", "connect 93.184.216.34:80"]
    );
    assert_eq!(browse(&entrance, "nowhere.test", 80).await.unwrap_err(), 4);
}

#[tokio::test]
async fn a_slow_address_does_not_keep_the_next_one_waiting() {
    // Nobody answers at the first address: the system keeps it full.
    let full = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let slow = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 35));
    let spy = Spy::default();
    spy.names("two.test", &[slow, PUBLIC]);
    let closed = full.local_addr().unwrap();
    drop(full);
    spy.leads(slow, closed);
    spy.leads(PUBLIC, echo().await);
    let entrance = entrance(&straight(&spy));
    talk(
        &mut browse(&entrance, "two.test", 80).await.unwrap(),
        b"hello",
    )
    .await;
}

/// Whatever a page has open ends at once: it may go on for hours otherwise.
#[tokio::test]
async fn nothing_goes_through_an_entrance_that_is_shut() {
    let spy = Spy::default();
    spy.names("site.test", &[PUBLIC]);
    spy.leads(PUBLIC, echo().await);
    let entrance = entrance(&straight(&spy));
    let mut open = browse(&entrance, "site.test", 80).await.unwrap();
    talk(&mut open, b"hello").await;
    spy.seen();

    entrance.shut();
    let mut rest = Vec::new();
    let ended = timeout(SHORT, open.read_to_end(&mut rest)).await;
    assert!(ended.is_ok() && rest.is_empty(), "{ended:?}");
    let mut knock = TcpStream::connect((Ipv4Addr::LOCALHOST, entrance.port()))
        .await
        .unwrap();
    let _ = knock.write_all(&[5, 1, 0]).await;
    let answer = timeout(SHORT, knock.read_to_end(&mut rest)).await;
    assert!(answer.is_ok() && rest.is_empty(), "{answer:?}");
    assert_eq!(spy.seen(), Vec::<String>::new());

    entrance.shut();
    entrance.open_again(None);
    let mut again = browse(&entrance, "site.test", 80).await.unwrap();
    talk(&mut again, b"hello").await;
}

#[tokio::test]
async fn whoever_does_not_speak_socks_learns_nothing() {
    let entrance = entrance(&straight(&Spy::default()));
    for words in [
        &b"GET / HTTP/1.1\r\n\r\n"[..],
        b"CONNECT a:1 HTTP/1.1\r\n\r\n",
        b"\x04\x01",
        b"\x16\x03\x01",
    ] {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, entrance.port()))
            .await
            .unwrap();
        stream.write_all(words).await.unwrap();
        let mut answer = Vec::new();
        let _ = timeout(Duration::from_secs(5), stream.read_to_end(&mut answer))
            .await
            .unwrap();
        assert_eq!(answer, b"", "{words:?}");
    }
    // Only a password is offered: nobody here takes one.
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, entrance.port()))
        .await
        .unwrap();
    stream.write_all(&[5, 1, 2]).await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.unwrap();
    assert_eq!(answer, [5, 0xff]);
}

#[tokio::test]
async fn a_strange_request_gets_its_own_code() {
    let entrance = entrance(&straight(&Spy::default()));
    for (request, code) in [
        (&[5, 2, 0, 1, 1, 1, 1, 1, 0, 80][..], 7),
        (&[5, 1, 0, 9], 8),
        (&[5, 1, 0, 1, 1, 1, 1, 1, 0, 0], 1),
        (&[5, 1, 0, 3, 3, b'a', b' ', b'b', 0, 80], 1),
    ] {
        assert_eq!(
            ask(entrance.port(), request).await.unwrap_err(),
            code,
            "{request:?}"
        );
    }
}

struct Radio {
    /// The association lives as long as this connection.
    control: TcpStream,
    socket: UdpSocket,
}

impl Radio {
    async fn open(entrance: &Entrance) -> Result<Self, u8> {
        let request = [5, 3, 0, 1, 0, 0, 0, 0, 0, 0];
        let (control, port) = ask(entrance.port(), &request).await?;
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        socket.connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        Ok(Self { control, socket })
    }

    async fn send(&self, name: &str, text: &[u8]) {
        let mut packet = vec![0, 0, 0, 3, u8::try_from(name.len()).unwrap()];
        packet.extend(name.as_bytes());
        packet.extend([0, 80]);
        packet.extend(text);
        self.socket.send(&packet).await.unwrap();
    }

    async fn hear(&self) -> Option<Vec<u8>> {
        let mut packet = vec![0; 65_536];
        let length = timeout(SHORT, self.socket.recv(&mut packet))
            .await
            .ok()?
            .ok()?;
        assert_eq!(packet[..4], [0, 0, 0, 1]);
        Some(packet[10..length].to_vec())
    }
}

#[tokio::test]
async fn datagrams_go_through_the_proxies_that_carry_them() {
    let outside = Outside::with_a_site().await;
    for (kind, login, password) in [
        (Kind::Socks5, "alice", "secret"),
        (Kind::Shadowsocks(Cipher::Aes128Gcm), "", "secret"),
        (Kind::Shadowsocks(Cipher::Blake3Aes128Gcm), "", KEY),
    ] {
        let server = proxy(&outside, kind, login, password).await;
        let spy = Spy::default();
        spy.names("proxy.test", &[server.ip()]);
        let hop = named_hop(kind, "proxy.test", server.port(), login, password);
        let mut limits = limits();
        limits.associations = 2;
        let entrance = entrance_with(&through(&spy, vec![hop]), limits);
        let radio = Radio::open(&entrance).await.unwrap();
        for text in [&b"one"[..], b"two", &[7; 1200]] {
            radio.send(SITE, text).await;
            assert_eq!(radio.hear().await.as_deref(), Some(text), "{kind:?}");
        }
        assert_eq!(outside.asked(), [SITE; 3], "{kind:?}");

        // Closed places stay closed, and nobody else may use the association.
        radio.send("localhost", b"no").await;
        let mut stranger = Radio::open(&entrance).await.unwrap();
        stranger
            .socket
            .connect(radio.socket.peer_addr().unwrap())
            .await
            .unwrap();
        stranger.send(SITE, b"mine").await;
        assert_eq!(radio.hear().await, None, "{kind:?}");
        assert_eq!(stranger.hear().await, None, "{kind:?}");
        assert_eq!(outside.asked(), Vec::<String>::new(), "{kind:?}");
        let mut seen = spy.seen().into_iter();
        assert!(
            seen.all(|seen| !seen.starts_with("lookup") || seen == "lookup proxy.test"),
            "{kind:?}"
        );

        assert_eq!(
            (entrance.counts().up, entrance.counts().down),
            (1206, 1206),
            "{kind:?}"
        );
        // Both end with their connections, and there is room for two others.
        assert_eq!(Radio::open(&entrance).await.err(), Some(1), "{kind:?}");
        stranger.control.shutdown().await.unwrap();
        drop(radio);
        let _others = [
            as_soon_as_possible(|| Radio::open(&entrance)).await,
            as_soon_as_possible(|| Radio::open(&entrance)).await,
        ];
    }
}

/// The next server of a program beside us carries none, and the program sends them past it.
#[tokio::test]
async fn datagrams_that_come_out_elsewhere_go_out_no_more() {
    let outside = Outside::with_a_site().await;
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let spy = Spy::default();
    spy.names("proxy.test", &[server.ip()]);
    let hop = named_hop(Kind::Socks5, "proxy.test", server.port(), "", "");
    let entrance = entrance(&through(&spy, vec![hop]));
    let radio = Radio::open(&entrance).await.unwrap();
    radio.send(SITE, b"one").await;
    assert_eq!(radio.hear().await.as_deref(), Some(&b"one"[..]));
    outside.asked();

    assert!(entrance.has_datagrams());
    entrance.look().ends_datagrams();
    assert!(!entrance.has_datagrams());
    // A page is told nothing of it.
    for radio in [radio, Radio::open(&entrance).await.unwrap()] {
        radio.send(SITE, b"two").await;
        assert_eq!(radio.hear().await, None);
    }
    assert_eq!(outside.asked(), Vec::<String>::new());
    talk(&mut browse(&entrance, SITE, 80).await.unwrap(), b"hello").await;
}

/// Datagrams go where the proxy has answered, whatever it says about itself.
#[tokio::test]
async fn datagrams_follow_the_connection_to_the_proxy() {
    let outside = Outside::with_a_site().await;
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let spy = Spy::default();
    // Nobody is at the first address: it is kept for examples.
    let gone = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9));
    spy.names("proxy.test", &[gone, server.ip()]);
    spy.leads(gone, closed_port());
    let hops = vec![named_hop(Kind::Socks5, "proxy.test", server.port(), "", "")];
    let entrance = entrance(&through(&spy, hops));
    let radio = Radio::open(&entrance).await.unwrap();
    radio.send(SITE, b"hello").await;
    assert_eq!(radio.hear().await.as_deref(), Some(&b"hello"[..]));
}

#[tokio::test]
async fn a_name_told_by_the_proxy_does_not_lead_datagrams_home() {
    const NAME: &str = "relay.test";
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let server = listener.local_addr().unwrap();
    let relay = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = relay.local_addr().unwrap().port().to_be_bytes();
    let answers = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        stream.read_exact(&mut [0; 3]).await.unwrap();
        stream.write_all(&[5, 0]).await.unwrap();
        stream.read_exact(&mut [0; 10]).await.unwrap();
        let length = u8::try_from(NAME.len()).unwrap();
        let answer = [&[5, 0, 0, 3, length], NAME.as_bytes(), &port].concat();
        stream.write_all(&answer).await.unwrap();
        stream
    };
    let spy = Spy::default();
    spy.names(NAME, &[Ipv4Addr::new(192, 168, 1, 1).into()]);
    spy.names("proxy.test", &[server.ip()]);
    let hop = named_hop(Kind::Socks5, "proxy.test", server.port(), "", "");
    let entrance = entrance(&through(&spy, vec![hop]));
    let (radio, _control) = tokio::join!(Radio::open(&entrance), answers);
    let radio = radio.unwrap();
    radio.send(SITE, b"hello").await;
    let heard = timeout(SHORT, relay.recv(&mut [0; 64])).await;
    assert!(heard.is_ok(), "it went elsewhere");
}

/// A name nobody tells about holds up only what is meant for it.
#[tokio::test]
async fn a_slow_name_does_not_stop_other_datagrams() {
    let spy = Spy::default();
    spy.names(SITE, &[PUBLIC]);
    spy.keeps_silent_about("slow.test");
    let entrance = entrance(&straight(&spy));
    let radio = Radio::open(&entrance).await.unwrap();
    radio.send("slow.test", b"one").await;
    radio.send(SITE, b"two").await;
    settle(|| spy.seen().contains(&format!("lookup {SITE}"))).await;
}

/// A browser that knows no names in datagrams asks about its address all the same.
#[tokio::test]
async fn a_question_without_a_name_is_answered_by_our_servers() {
    let outside = Outside::with_a_site().await;
    outside.exits_at([198, 51, 100, 7].into()).await;
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let spy = Spy::default();
    let entrance = entrance(&through(&spy, vec![hop(Kind::Socks5, server, "", "")]));
    let radio = Radio::open(&entrance).await.unwrap();
    let question = [&[0, 1, 0, 0, 0x21, 0x12, 0xa4, 0x42][..], &[7; 12]].concat();
    let nameless = NAMELESS.to_string();
    radio.send(&nameless, &question).await;
    let mut packet = [0; 256];
    let length = radio.socket.recv(&mut packet).await.unwrap();
    // From whom the browser has asked, not from whom it was.
    assert_eq!(packet[..10], [0, 0, 0, 1, 192, 0, 2, 1, 0, 80]);
    assert_eq!(packet[length - 4..length], [198, 51, 100, 7]);
    assert_eq!(outside.asked(), ["silent.test", "stun.test"]);
    // Anything else would be for a server nobody knows.
    radio.send(&nameless, b"hello").await;
    radio
        .send(&nameless, &[&question[..], b"more"].concat())
        .await;
    assert_eq!(radio.hear().await, None);
    assert_eq!(outside.asked(), Vec::<String>::new());
}

/// The VPN of the computer has broken off: the next connection would show sites its address.
#[tokio::test]
async fn nothing_goes_out_once_the_computer_has_moved() {
    let spy = Spy::default();
    spy.names(SITE, &[PUBLIC]);
    spy.leads(PUBLIC, echo().await);
    let entrance = entrance(&straight(&spy));
    let radio = Radio::open(&entrance).await.unwrap();
    talk(&mut browse(&entrance, SITE, 80).await.unwrap(), b"hello").await;
    assert_eq!(entrance.trouble(), None);
    spy.seen();

    spy.moves();
    assert!(browse(&entrance, SITE, 80).await.is_err());
    assert!(Radio::open(&entrance).await.is_err());
    // An association from before is no way around.
    radio.send(SITE, b"where am I").await;
    assert_eq!(radio.hear().await, None);
    assert_eq!(spy.seen(), Vec::<String>::new());
    let trouble = entrance.trouble().unwrap();
    assert_eq!(trouble.problem, NetProblem::Moved);
}

/// K7: a page that calls somebody learns what it would learn in any network that lets no
/// datagrams through, and nothing leaves.
#[tokio::test]
async fn datagrams_are_lost_where_they_cannot_go() {
    let outside = Outside::with_a_site().await;
    let socks = proxy(&outside, Kind::Socks5, "", "").await;
    let http = proxy(&outside, Kind::Http, "", "").await;
    let spy = Spy::default();
    let mut entrances: Vec<Entrance> = [
        vec![hop(Kind::Http, http, "", "")],
        vec![hop(Kind::Socks4, http, "", "")],
        vec![
            hop(Kind::Socks5, socks, "", ""),
            hop(Kind::Socks5, socks, "", ""),
        ],
    ]
    .map(|hops| entrance(&through(&spy, hops)))
    .into();
    // The proxy could, but the check saw no answer.
    let route = through(&spy, vec![hop(Kind::Socks5, socks, "", "")]);
    let listener = hp_platform::net::listen_on_loopback(0).unwrap();
    let (opening, probes) = (Opening::default(), Outside::unwatched());
    entrances.push(Entrance::open(listener, route, opening, &probes, limits()).unwrap());
    for entrance in &entrances {
        let radio = Radio::open(entrance).await.unwrap();
        radio.send(SITE, b"where am I").await;
        assert_eq!(radio.hear().await, None);
    }
    assert_eq!(outside.asked(), Vec::<String>::new());
    assert_eq!(spy.seen(), Vec::<String>::new());
}

#[tokio::test]
async fn two_profiles_on_one_way_do_not_mix() {
    let outside = Outside::with_a_site().await;
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, server, "", "")]);
    let (first, second) = (entrance(&route), entrance(&route));
    assert_ne!(first.port(), second.port());
    let mut one = browse(&first, SITE, 80).await.unwrap();
    let mut two = browse(&second, SITE, 80).await.unwrap();
    talk(&mut one, b"hello").await;
    assert_eq!(first.counts(), Counts { up: 5, down: 5 });
    assert_eq!(second.counts(), Counts::default());

    let port = first.port();
    drop(first);
    assert!(matches!(
        timeout(SHORT, one.read(&mut [0])).await.unwrap(),
        Ok(0) | Err(_)
    ));
    talk(&mut two, b"still here").await;
    settle(|| hp_platform::net::listen_on_loopback(port).is_ok()).await;
}

#[tokio::test]
async fn an_entrance_holds_only_so_much() {
    let outside = Outside::with_a_site().await;
    let server = proxy(&outside, Kind::Socks5, "", "").await;
    let route = through(&Spy::default(), vec![hop(Kind::Socks5, server, "", "")]);
    let mut limits = limits();
    (limits.connections, limits.associations) = (2, 1);
    let entrance = entrance_with(&route, limits);
    let held = [
        browse(&entrance, SITE, 80).await,
        browse(&entrance, SITE, 80).await,
    ];
    assert_eq!(browse(&entrance, SITE, 80).await.unwrap_err(), 1);
    let radio = Radio::open(&entrance).await.unwrap();
    assert_eq!(Radio::open(&entrance).await.err(), Some(1));

    drop((held, radio));
    let mut site = as_soon_as_possible(|| browse(&entrance, SITE, 80)).await;
    talk(&mut site, b"room again").await;
}

#[tokio::test]
async fn everybody_who_comes_in_takes_room() {
    let route = straight(&Spy::default());
    let room_for_one = || {
        let mut limits = limits();
        limits.everywhere = Arc::new(Semaphore::new(1));
        entrance_with(&route, limits)
    };
    // Whoever has not said yet what they want.
    let entrance = room_for_one();
    let _silent = knock(&entrance).await;
    assert!(is_shown_out(&entrance).await);
    // Whoever sends datagrams.
    let entrance = room_for_one();
    let _radio = Radio::open(&entrance).await.unwrap();
    assert!(is_shown_out(&entrance).await);
}

/// Whether the next one who comes hears nothing but the end.
async fn is_shown_out(entrance: &Entrance) -> bool {
    let mut late = knock(entrance).await;
    let end = timeout(SHORT, late.read_u8()).await;
    end.is_ok_and(|read| read.is_err())
}

async fn knock(entrance: &Entrance) -> TcpStream {
    let door = (Ipv4Addr::LOCALHOST, entrance.port());
    TcpStream::connect(door).await.unwrap()
}

/// Nobody listens there.
fn closed_port() -> SocketAddr {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.local_addr().unwrap()
}

/// Until there is room for it.
async fn as_soon_as_possible<T>(open: impl AsyncFn() -> Result<T, u8>) -> T {
    let opened = async {
        loop {
            match open().await {
                Ok(opened) => return opened,
                Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        }
    };
    let opened = timeout(Duration::from_secs(5), opened).await;
    opened.expect("there is no room")
}

async fn settle(done: impl Fn() -> bool) {
    timeout(Duration::from_secs(5), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("it did not settle");
}
