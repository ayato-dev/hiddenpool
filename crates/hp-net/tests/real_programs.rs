//! Every kind of server with the real Xray at both ends, and the real Tor. `HIDDENPOOL_XRAY`
//! and `HIDDENPOOL_TOR` are the ways to the programs, and the tests are started by
//! `cargo test -p hp-net --all-features --test real_programs -- --ignored`. Only Tor leaves this
//! computer.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stdout,
    reason = "a broken helper must fail its test"
)]

use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hp_domain::Secret;
use hp_domain::route::tor::{Bridges, Tor};
use hp_domain::route::{
    Exit, Line, Listed, NetProblem, Protocol, Way, parse_line, xray::ServerKeys,
};
use hp_net::Route;
use hp_net::System;
use hp_net::check::{Depth, Services, check};
use hp_net::world::{Outside, SITE, Spy, browse, entrance, talk};
use hp_platform::net::listen_on_loopback;
use hp_platform::process::{Child, SpawnSpec, environment_without, spawn_with_input};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

const ID: &str = "0c5a4c8e-2f6b-4d3a-9e1f-7a8b9c0d1e2f";
const NAME: &str = "vpn.test";

fn xray() -> PathBuf {
    std::env::var_os("HIDDENPOOL_XRAY").unwrap().into()
}

fn free_port() -> u16 {
    listen_on_loopback(0).unwrap().local_addr().unwrap().port()
}

struct Certificate {
    settings: Value,
    /// SHA-256 of it.
    pin: String,
}

fn certificate() -> Certificate {
    let made = rcgen::generate_simple_self_signed([NAME.to_owned()]).unwrap();
    let lines = |pem: String| pem.lines().map(str::to_owned).collect::<Vec<_>>();
    Certificate {
        settings: json!([{
            "certificate": lines(made.cert.pem()),
            "key": lines(made.signing_key.serialize_pem()),
        }]),
        pin: hp_platform::digits::hex(&Sha256::digest(made.cert.der())),
    }
}

/// A server that leads every connection to `site`.
async fn serve(
    protocol: &str,
    settings: Value,
    stream: Value,
    port: u16,
    site: SocketAddr,
) -> Child {
    let settings = json!({
        "log": { "loglevel": "warning" },
        "inbounds": [{
            "listen": "127.0.0.1", "port": port, "protocol": protocol,
            "settings": settings, "streamSettings": stream,
        }],
        "outbounds": [{ "protocol": "freedom", "settings": {
            "redirect": site.to_string(),
            // On its own it keeps connections away from this computer.
            "finalRules": [{ "action": "allow" }],
        } }],
    });
    let spec = SpawnSpec {
        program: xray(),
        args: ["run", "-config", "stdin:"].map(OsString::from).into(),
        env: environment_without(|_| false),
    };
    let input = Secret::new(settings.to_string().into_bytes());
    let child = spawn_with_input(spec, false, input).await.unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    if let Some(code) = child.process.exit_code() {
        let mut words = Vec::new();
        let _ = tokio::io::AsyncReadExt::read_to_end(&mut { child.output }, &mut words).await;
        let words = String::from_utf8_lossy(&words).into_owned();
        panic!("the server of {protocol} ended with {code}: {words}");
    }
    child
}

async fn route(link: &str) -> Arc<Route> {
    let Line::Other(Listed {
        way: Way::Xray(server),
        password,
        ..
    }) = parse_line(link, &Protocol::Unknown)
    else {
        panic!("{link}")
    };
    let keys = ServerKeys::read(password.expose());
    let dialer = Arc::new(Spy::default());
    let route = Route::xray(&xray(), &[], &server, &keys, dialer).await;
    Arc::new(route.unwrap())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Xray"]
async fn a_site_opens_through_every_kind_of_server() {
    let outside = Outside::with_a_site().await;
    let site = outside.address_of(SITE);
    let Certificate { settings, pin } = certificate();
    let tls = |alpn: &[&str]| json!({ "certificates": settings, "alpn": alpn });
    let clients = json!({ "clients": [{ "id": ID }], "decryption": "none" });
    let cover = format!("security=tls&sni={NAME}&pcs={pin}");
    let with = |network: &str, own: Value| {
        let mut stream = json!({ "network": network, "security": "tls", "tlsSettings": tls(&["h2", "http/1.1"]) });
        stream[format!("{network}Settings")] = own;
        stream
    };
    let path = json!({ "path": "/a" });
    let secret = [7; 32];
    let private = boringtun::x25519::StaticSecret::from(secret);
    let public = URL_SAFE_NO_PAD.encode(boringtun::x25519::PublicKey::from(&private).as_bytes());
    let trojan = json!({ "clients": [{ "password": "s3cret" }] });
    // The site REALITY hides behind: any TLS 1.3 will do.
    let target = free_port();
    let _target = serve(
        "trojan",
        trojan.clone(),
        with("raw", json!({})),
        target,
        site,
    )
    .await;
    let reality = json!({ "network": "raw", "security": "reality", "realitySettings": {
        "target": format!("127.0.0.1:{target}"), "serverNames": [NAME], "shortIds": ["6ba8"],
        "privateKey": URL_SAFE_NO_PAD.encode(secret),
    } });
    let vision = json!({
        "clients": [{ "id": ID, "flow": "xtls-rprx-vision" }], "decryption": "none"
    });
    let hysteria = json!({
        "network": "hysteria", "security": "tls", "tlsSettings": tls(&["h3"]),
        "hysteriaSettings": { "version": 2, "auth": "s3cret" },
        "finalmask": { "udp": [{ "type": "salamander", "settings": { "password": "m4sk" } }] },
    });
    let kinds = [
        (
            "vless",
            clients.clone(),
            json!({ "network": "raw" }),
            format!("vless://{ID}@HERE"),
        ),
        (
            "vless",
            vision.clone(),
            with("raw", json!({})),
            format!("vless://{ID}@HERE?{cover}&flow=xtls-rprx-vision"),
        ),
        (
            "vless",
            vision.clone(),
            reality,
            format!(
                "vless://{ID}@HERE?security=reality&sni={NAME}&pbk={public}&sid=6ba8&flow=xtls-rprx-vision"
            ),
        ),
        (
            "vless",
            clients.clone(),
            with("ws", path.clone()),
            format!("vless://{ID}@HERE?{cover}&type=ws&path=%2Fa&alpn=http%2F1.1"),
        ),
        (
            "vless",
            clients.clone(),
            with("grpc", json!({ "serviceName": "a" })),
            format!(
                "vless://{ID}@HERE?security=tls&sni={NAME}&pcs={},{pin}&type=grpc&serviceName=a",
                "ab".repeat(32)
            ),
        ),
        (
            "vless",
            clients.clone(),
            with("httpupgrade", path),
            format!("vless://{ID}@HERE?{cover}&type=httpupgrade&path=%2Fa&alpn=http%2F1.1"),
        ),
        (
            "vless",
            clients.clone(),
            with(
                "xhttp",
                json!({ "path": "/a", "sessionIDPlacement": "cookie" }),
            ),
            format!(
                "vless://{ID}@HERE?{cover}&type=xhttp&path=%2Fa&alpn=h2&extra=\
                 %7B%22sessionIDPlacement%22%3A%22cookie%22%7D"
            ),
        ),
        (
            "vmess",
            json!({ "clients": [{ "id": ID }] }),
            json!({ "network": "raw" }),
            format!("vmess://{ID}@HERE"),
        ),
        (
            "trojan",
            trojan,
            with("raw", json!({})),
            format!("trojan://s3cret@HERE?{cover}"),
        ),
        (
            "hysteria",
            json!({ "version": 2, "clients": [{ "auth": "s3cret" }] }),
            hysteria,
            format!(
                "hy2://s3cret@HERE?sni={NAME}&pinSHA256={pin}&obfs=salamander&obfs-password=m4sk"
            ),
        ),
    ];
    let tries = kinds.map(|(protocol, settings, stream, link)| async move {
        let port = free_port();
        let link = link.replace("HERE", &format!("127.0.0.1:{port}"));
        let _server = serve(protocol, settings, stream.clone(), port, site).await;
        let route = route(&link).await;
        let door = entrance(&route);
        let opened = tokio::time::timeout(Duration::from_secs(8), async {
            let mut site = browse(&door, SITE, 80).await.unwrap();
            talk(&mut site, b"hello through the server").await;
        });
        let is_fine = opened.await.is_ok();
        println!(
            "{is_fine}: {protocol} {} {}",
            stream["network"], stream["security"]
        );
        is_fine
    });
    let all = futures::future::join_all(tries).await;
    assert!(all.iter().all(|is_fine| *is_fine));
}

/// A server says nothing to a stranger, so for a person a wrong key is the same as nobody there.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Xray"]
async fn a_server_that_does_not_let_in_is_told_about() {
    let outside = Outside::with_a_site().await;
    let site = outside.address_of(SITE);
    let port = free_port();
    let clients = json!({ "clients": [{ "id": ID }], "decryption": "none" });
    let _server = serve("vless", clients, json!({ "network": "raw" }), port, site).await;
    let stranger = ID.replace("0c5a", "ffff");
    for link in [
        format!("vless://{stranger}@127.0.0.1:{port}"),
        format!("vless://{ID}@127.0.0.1:{}", free_port()),
    ] {
        let route = route(&link).await;
        let report = check(&route, &Outside::probes(), Depth::LAUNCH, 1).await;
        assert_eq!(report.exit, Exit::Unknown { answers: 0 }, "{link}");
        let problem = report.problem.map(|problem| problem.problem);
        assert_eq!(problem, Some(NetProblem::ServerSilent), "{link}");
    }
}

/// Two profiles come out of the network at different places of one country, and each stays
/// where it is.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Tor and the internet"]
async fn profiles_come_out_of_tor_apart() {
    let program = PathBuf::from(std::env::var_os("HIDDENPOOL_TOR").unwrap());
    let folder = tempfile::tempdir().unwrap();
    let tor = Tor {
        country: Some("DE".into()),
        bridges: Bridges::None,
    };
    let since = std::time::Instant::now();
    let route = Route::tor(&program, &[], folder.path(), &tor, "", Arc::new(System)).await;
    let route = Arc::new(route.unwrap());
    println!("in the network after {:?}", since.elapsed());
    let seen = [Uuid::new_v4(), Uuid::new_v4()].map(|id| {
        let route = Arc::clone(&route).apart(id);
        async move {
            let probes = Services::default().hidden;
            let first = check(&route, &probes, Depth::LAUNCH, 1).await;
            let again = check(&route, &probes, Depth::LAUNCH, 1).await;
            println!(
                "{:?}, then {:?}, {:?} ms",
                first.exit, again.exit, first.latency_ms
            );
            (first.exit, again.exit)
        }
    });
    let seen = futures::future::join_all(seen).await;
    for (first, again) in &seen {
        assert!(
            matches!(first, hp_domain::route::Exit::Known { .. }),
            "{first:?}"
        );
        assert_eq!(first, again, "the address has jumped");
    }
}

/// The bridges that come with Tor, for where it is closed.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Tor and the internet"]
async fn tor_comes_in_over_bridges() {
    let program = PathBuf::from(std::env::var_os("HIDDENPOOL_TOR").unwrap());
    let program = &program;
    let ways = [Bridges::Obfs4, Bridges::Snowflake].map(|bridges| async move {
        let folder = tempfile::tempdir().unwrap();
        let tor = Tor {
            country: None,
            bridges,
        };
        let since = std::time::Instant::now();
        let route = Route::tor(program, &[], folder.path(), &tor, "", Arc::new(System)).await;
        println!(
            "{bridges:?}: {:?} after {:?}",
            route.is_ok(),
            since.elapsed()
        );
        route.is_ok()
    });
    let ways = futures::future::join_all(ways).await;
    assert_eq!(ways, [true, true]);
}
