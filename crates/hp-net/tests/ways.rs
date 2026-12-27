//! Connections through every kind of proxy, and what a browser gets when one of them fails.

use std::net::Ipv4Addr;
use std::time::Duration;

use hp_domain::route::{Cipher, HopProblem, NetProblem, Protocol};
use hp_net::Route;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use hp_net::world::{
    KEY, Kind, Outside, PUBLIC, SITE, Spy, browse, echo, entrance, hop, named_hop, proxy, talk,
    through,
};

const PASSWORD: &str = "p:@%2F ключ";
const KINDS: [(Kind, &str, &str); 9] = [
    (Kind::Http, "", ""),
    (Kind::Http, "alice", PASSWORD),
    (Kind::Https, "alice", PASSWORD),
    (Kind::Socks4, "", ""),
    (Kind::Socks4, "alice", ""),
    (Kind::Socks5, "", ""),
    (Kind::Socks5, "alice", PASSWORD),
    (Kind::Shadowsocks(Cipher::ChaCha20Poly1305), "", PASSWORD),
    (Kind::Shadowsocks(Cipher::Blake3Aes128Gcm), "", KEY),
];

/// K2 and K6: whatever the kind, the only connection from here goes to the proxy, and the name
/// of the site is looked up by the proxy alone.
#[tokio::test]
async fn every_kind_of_proxy_carries_a_connection_and_nothing_goes_past_it() {
    let outside = Outside::with_a_site().await;
    for (kind, login, password) in KINDS {
        let server = proxy(&outside, kind, login, password).await;
        let spy = Spy::default();
        spy.names("proxy.test", &[server.ip()]);
        let hops = vec![named_hop(
            kind,
            "proxy.test",
            server.port(),
            login,
            password,
        )];
        let entrance = entrance(&through(&spy, hops));

        let mut stream = browse(&entrance, SITE, 443).await.unwrap();
        talk(&mut stream, b"hello").await;
        talk(&mut stream, &vec![7; 300_000]).await;
        stream.shutdown().await.unwrap();
        assert_eq!(
            stream.read(&mut [0]).await.unwrap(),
            0,
            "{kind:?}: the end did not come"
        );

        assert_eq!(outside.asked(), [SITE], "{kind:?}");
        let way = ["lookup proxy.test".to_owned(), format!("connect {server}")];
        assert_eq!(spy.seen(), way, "{kind:?}");
        assert_eq!(entrance.counts().up, 300_005, "{kind:?}");
        assert_eq!(entrance.counts().down, 300_005, "{kind:?}");
    }
}

#[tokio::test]
async fn a_chain_goes_through_every_proxy_in_order() {
    let outside = Outside::with_a_site().await;
    let kinds = [
        (Kind::Socks5, "alice", PASSWORD),
        (Kind::Https, "bob", "b"),
        (Kind::Shadowsocks(Cipher::Blake3Aes128Gcm), "", KEY),
        (Kind::Socks4, "", ""),
        (Kind::Http, "", ""),
    ];
    let spy = Spy::default();
    let mut hops = Vec::new();
    for (number, (kind, login, password)) in kinds.into_iter().enumerate() {
        let server = proxy(&outside, kind, login, password).await;
        let name = format!("proxy{number}.test");
        // Only the first name means something here. The rest are known to the proxies.
        if number == 0 {
            spy.names(&name, &[server.ip()]);
        } else {
            outside.names(&name, server);
        }
        hops.push(named_hop(kind, &name, server.port(), login, password));
    }
    let first = hops[0].proxy.port;
    let entrance = entrance(&through(&spy, hops));
    talk(
        &mut browse(&entrance, SITE, 80).await.unwrap(),
        b"through five",
    )
    .await;

    assert_eq!(
        outside.asked(),
        [
            "proxy1.test",
            "proxy2.test",
            "proxy3.test",
            "proxy4.test",
            SITE
        ]
    );
    let way = [
        "lookup proxy0.test".to_owned(),
        format!("connect 127.0.0.1:{first}"),
    ];
    assert_eq!(spy.seen(), way);
}

/// A refusal names the proxy that refused.
#[tokio::test]
async fn a_wrong_password_is_told_apart_and_belongs_to_its_proxy() {
    let outside = Outside::with_a_site().await;
    let good = proxy(&outside, Kind::Socks5, "", "").await;
    for kind in [Kind::Http, Kind::Https, Kind::Socks4, Kind::Socks5] {
        let server = proxy(&outside, kind, "alice", "right").await;
        outside.names("second.test", server);
        let password = if matches!(kind, Kind::Socks4) {
            ""
        } else {
            "wrong"
        };
        let hops = vec![
            hop(Kind::Socks5, good, "", ""),
            named_hop(kind, "second.test", server.port(), "mallory", password),
        ];
        let entrance = entrance(&through(&Spy::default(), hops));
        assert_eq!(
            browse(&entrance, SITE, 80).await.unwrap_err(),
            1,
            "{kind:?}"
        );
        let trouble = entrance.trouble();
        let expected = HopProblem {
            hop: 1,
            problem: NetProblem::Rejected,
        };
        assert_eq!(trouble, Some(expected), "{kind:?}");
    }
    let nobody = vec![hop(
        Kind::Socks5,
        proxy(&outside, Kind::Socks5, "a", "b").await,
        "",
        "",
    )];
    let entrance = entrance(&through(&Spy::default(), nobody));
    assert_eq!(browse(&entrance, SITE, 80).await.unwrap_err(), 1);
    assert_eq!(entrance.trouble().unwrap().problem, NetProblem::Rejected);
}

/// K3: the proxy is gone, so there is no network.
#[tokio::test]
async fn a_dead_proxy_means_no_network() {
    let outside = Outside::with_a_site().await;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let server = listener.local_addr().unwrap();
    let spy = Spy::default();
    spy.names(SITE, &[PUBLIC]);
    spy.leads(PUBLIC, echo().await);

    // It breaks in the middle of the talk.
    spy.names("proxy.test", &[server.ip()]);
    let hop = named_hop(Kind::Http, "proxy.test", server.port(), "", "");
    let entrance = entrance(&through(&spy, vec![hop]));
    let answering = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = vec![0; 1024];
        let _ = stream.read(&mut request).await.unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\n\r\nhalf")
            .await
            .unwrap();
        stream
    };
    let (stream, server_side) = tokio::join!(browse(&entrance, SITE, 80), answering);
    let mut stream = stream.unwrap();
    let mut half = [0; 4];
    stream.read_exact(&mut half).await.unwrap();
    assert_eq!(&half, b"half", "what came with the answer was lost");
    drop((server_side, listener));
    assert!(matches!(stream.read(&mut half).await, Ok(0) | Err(_)));

    assert_eq!(browse(&entrance, SITE, 80).await.unwrap_err(), 1);
    assert_eq!(
        entrance.trouble().unwrap().problem,
        NetProblem::ServerRefused
    );
    let way = ["lookup proxy.test".to_owned(), format!("connect {server}")];
    assert_eq!(
        spy.seen(),
        [way.clone(), way].concat(),
        "something went past the proxy"
    );
    assert_eq!(outside.asked(), Vec::<String>::new());
}

#[tokio::test]
async fn a_silent_proxy_is_told_of_and_does_not_hold_a_browser_for_ever() {
    // The one says nothing at all, the other only never answers about a site.
    for kind in [Kind::Socks5, Kind::Http] {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let server = listener.local_addr().unwrap();
        let route = through(&Spy::default(), vec![hop(kind, server, "", "")]);
        let entrance = entrance(&route);
        let silent = async {
            let taken = listener.accept().await.unwrap();
            // The clock jumps ahead whenever there is nothing to do.
            tokio::time::pause();
            (taken, tokio::time::Instant::now())
        };
        let (answer, (_taken, since)) = tokio::join!(browse(&entrance, SITE, 80), silent);
        assert!(answer.is_err());
        assert!(since.elapsed() < Duration::from_secs(25));
        tokio::time::resume();
        let trouble = entrance.trouble().unwrap();
        assert_eq!(
            (trouble.hop, trouble.problem),
            (0, NetProblem::ServerSilent)
        );
    }
}

#[tokio::test]
async fn a_wrong_kind_of_proxy_is_recognised() {
    let outside = Outside::with_a_site().await;
    let http = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let web = http.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = http.accept().await {
            let mut request = [0; 64];
            let _ = stream.read(&mut request).await;
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
        }
    });
    let socks = proxy(&outside, Kind::Socks5, "", "").await;
    for (kind, server, problem) in [
        (Kind::Socks5, web, NetProblem::SpeaksHttp),
        (Kind::Socks4, web, NetProblem::SpeaksHttp),
        (Kind::Http, socks, NetProblem::SpeaksSocks5),
        (Kind::Socks4, socks, NetProblem::SpeaksSocks5),
        (Kind::Https, web, NetProblem::Tls),
    ] {
        let entrance = entrance(&through(&Spy::default(), vec![hop(kind, server, "", "")]));
        assert_eq!(browse(&entrance, SITE, 80).await.unwrap_err(), 1);
        assert_eq!(entrance.trouble().unwrap().problem, problem, "{kind:?}");
    }
}

/// A certificate nobody vouches for is refused until the person says otherwise.
#[tokio::test]
async fn a_strange_certificate_is_refused() {
    let outside = Outside::with_a_site().await;
    let server = proxy(&outside, Kind::Https, "", "").await;
    let mut strict = hop(Kind::Https, server, "", "");
    strict.proxy.protocol = Protocol::Https {
        server_name: Some("proxy.test".parse().unwrap()),
        insecure: false,
    };
    let entrance = entrance(&through(&Spy::default(), vec![strict]));
    assert_eq!(browse(&entrance, SITE, 80).await.unwrap_err(), 1);
    assert_eq!(entrance.trouble().unwrap().problem, NetProblem::Certificate);
}

/// What the site does wrong is told to the browser and is no trouble of the proxy.
#[tokio::test]
async fn a_name_nobody_knows_is_not_the_fault_of_the_proxy() {
    let outside = Outside::with_a_site().await;
    for (kind, code) in [(Kind::Socks5, 4), (Kind::Http, 1), (Kind::Socks4, 1)] {
        let server = proxy(&outside, kind, "", "").await;
        let entrance = entrance(&through(&Spy::default(), vec![hop(kind, server, "", "")]));
        assert_eq!(
            browse(&entrance, "nowhere.test", 80).await.unwrap_err(),
            code,
            "{kind:?}"
        );
        assert_eq!(entrance.trouble(), None, "{kind:?}");
    }
}

/// K8: an address the way cannot carry gets a refusal, not another way.
#[tokio::test]
async fn an_ipv6_address_does_not_go_around_a_proxy_that_cannot_carry_it() {
    let outside = Outside::with_a_site().await;
    let server = proxy(&outside, Kind::Socks4, "", "").await;
    let spy = Spy::default();
    let entrance = entrance(&through(&spy, vec![hop(Kind::Socks4, server, "", "")]));
    assert_eq!(
        browse(&entrance, "2606:4700::1111", 443).await.unwrap_err(),
        3
    );
    assert_eq!(spy.seen(), [format!("connect {server}")]);
}

#[test]
fn a_proxy_that_cannot_work_is_refused_at_once() {
    let nobody = std::sync::Arc::new(Spy::default());
    assert!(Route::through(Vec::new(), nobody.clone()).is_err());
    let address = (Ipv4Addr::LOCALHOST, 1).into();
    let bad_key = hop(Kind::Shadowsocks(Cipher::Blake3Aes256Gcm), address, "", KEY);
    assert!(Route::through(vec![bad_key], nobody).is_err());
}
