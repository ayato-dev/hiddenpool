//! What the program itself loads, and which way (03 §10).
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{TestCore, core_with_places, ui_env};
use hp_domain::command::{CommandBus as _, Reply};
use hp_domain::error::ErrorCode;
use hp_fingerprint::sample::{Entry, bases};
use hp_net::world::{Kind, Outside, proxy};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::sync::watch;

const BERLIN: Entry = Entry {
    ip: Ipv4Addr::new(198, 51, 100, 1),
    country: "DE",
    city: "Berlin",
    point: (13.4, 52.52),
    network: "Example Net",
};

/// Gives out the base of any month and counts the requests.
struct Library {
    address: SocketAddr,
    /// Nobody is answered until it is open.
    is_open: watch::Sender<bool>,
    visits: Arc<Mutex<usize>>,
}

async fn library() -> Library {
    let (cities, networks) = bases(&[BERLIN]);
    let (cities, networks) = (packed(&cities), packed(&networks));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let visits = Arc::new(Mutex::new(0));
    let count = Arc::clone(&visits);
    let is_open = watch::Sender::new(true);
    let mut opens = is_open.subscribe();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            *count.lock().unwrap() += 1;
            let mut request = vec![0; 4096];
            let length = stream.read(&mut request).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..length]).into_owned();
            let file = if request.contains("city") {
                &cities
            } else {
                &networks
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                file.len()
            );
            let _ = opens.wait_for(|is_open| *is_open).await;
            let _ = stream.write_all(head.as_bytes()).await;
            if !request.starts_with("HEAD") {
                let _ = stream.write_all(file).await;
            }
            let _ = stream.shutdown().await;
        }
    });
    Library {
        address,
        is_open,
        visits,
    }
}

fn packed(content: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut packer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::none());
    packer.write_all(content).unwrap();
    packer.finish().unwrap()
}

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

/// Saves the proxy and lets the program load through it.
async fn go_through(core: &TestCore, proxy: &str) -> Value {
    let list = json!({ "text": proxy });
    let route = ask(core, "route_import", list).await["lines"][0]["route_id"].take();
    let chosen = json!({ "db": { "network.app_route": route } });
    ask(core, "settings_general_set", chosen).await;
    route
}

/// Asks for the base and waits until it is `wanted`.
async fn places(core: &TestCore, wanted: &str) -> Value {
    ask(core, "places_bring", json!({})).await;
    let mut places = Value::Null;
    for _ in 0..1500 {
        places = ask(core, "route_list", json!({})).await["places"].take();
        if places["state"] == wanted {
            return places;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("not {wanted}: {places}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_program_loads_through_the_chosen_proxy() {
    let library = library().await;
    let outside = Outside::default();
    // Only the proxy knows this name.
    outside.names("places.test", library.address);
    let server = proxy(&outside, Kind::Socks5, "alice", "s3cret").await;
    let core = core_with_places("http://places.test", || None).await;
    let route = go_through(&core, &format!("socks5://alice:s3cret@{server}")).await;
    places(&core, "ready").await;
    assert!(
        outside
            .asked()
            .iter()
            .any(|name| name.contains("places.test"))
    );

    let gone = json!({ "route_ids": [route], "reassign_to": null });
    let refused = core
        .dispatch(ui_env("route_delete", gone))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::RouteInUse);
    assert_eq!(refused.message.args["reason"], "program_goes_through");
}

/// K10: a broken proxy does not send the program the straight way.
#[tokio::test(flavor = "multi_thread")]
async fn without_the_proxy_nothing_is_loaded() {
    let library = library().await;
    let core = core_with_places(&format!("http://{}", library.address), || None).await;
    // Nobody listens on this port.
    let dead = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = dead.local_addr().unwrap();
    drop(dead);
    go_through(&core, &format!("socks5://{address}")).await;
    let lost = places(&core, "failed").await;
    assert_eq!(lost["problem"]["problem"], "proxy");
    assert_eq!(*library.visits.lock().unwrap(), 0);

    // The straight way is there again as soon as it is chosen.
    let straight = json!({ "db": { "network.app_route": null } });
    ask(&core, "settings_general_set", straight).await;
    places(&core, "ready").await;
}

/// Clients name the proxy of the system in many forms, and profiles understand them all.
#[tokio::test(flavor = "multi_thread")]
async fn the_program_goes_by_the_proxy_of_the_system_as_profiles_do() {
    static SYSTEM: Mutex<Option<String>> = Mutex::new(None);
    let library = library().await;
    let outside = Outside::default();
    outside.names("places.test", library.address);
    let http = proxy(&outside, Kind::Http, "", "").await;
    let socks = proxy(&outside, Kind::Socks5, "", "").await;
    for (seen, system) in [
        (1, format!("http={http};https={http}")),
        (2, format!("socks={socks}")),
    ] {
        *SYSTEM.lock().unwrap() = Some(system);
        let system = || SYSTEM.lock().unwrap().clone();
        let core = core_with_places("http://places.test", system).await;
        places(&core, "ready").await;
        let asked = outside.asked();
        let asked = asked.iter().filter(|name| name.contains("places.test"));
        assert!(asked.count() >= seen);
    }
}

/// Nobody has chosen this proxy in the program, so nobody is sent there to choose another one.
/// What is near is reached past it.
#[tokio::test(flavor = "multi_thread")]
async fn a_dead_proxy_of_the_system_is_no_fault_of_the_settings() {
    static DEAD: Mutex<Option<String>> = Mutex::new(None);
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    *DEAD.lock().unwrap() = Some(free.local_addr().unwrap().to_string());
    drop(free);
    let dead = || DEAD.lock().unwrap().clone();
    let core = core_with_places("http://places.test", dead).await;
    let lost = places(&core, "failed").await;
    assert_eq!(lost["problem"]["problem"], "network");

    let library = library().await;
    let core = core_with_places(&format!("http://{}", library.address), dead).await;
    places(&core, "ready").await;
}

/// The very first proxy is checked while the base of places is still being loaded.
#[tokio::test(flavor = "multi_thread")]
async fn a_place_is_told_as_soon_as_the_base_comes() {
    let library = library().await;
    library.is_open.send_replace(false);
    let core = core_with_places(&format!("http://{}", library.address), || None).await;
    let outside = Outside::default();
    outside.exits_at(BERLIN.ip).await;
    let server = proxy(&outside, Kind::Socks5, "alice", "s3cret").await;
    let list = json!({ "text": format!("socks5://alice:s3cret@{server}") });
    let route = ask(&core, "route_import", list).await["lines"][0]["route_id"].take();
    ask(&core, "route_check", json!({ "route_ids": [route] })).await;

    let last_check = async || {
        let card = json!({ "route_id": route });
        ask(&core, "route_get", card).await["last_check"].take()
    };
    while last_check().await["ip"] != "198.51.100.1" {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(last_check().await["place"], Value::Null);
    library.is_open.send_replace(true);
    while last_check().await["place"]["country"] != "DE" {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
