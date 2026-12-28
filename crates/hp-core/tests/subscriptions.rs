//! Subscriptions from their address to the profiles that use their servers.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{HOME, TestCore, is_asked_for, test_core, ui_env};
use hp_domain::command::{CommandBus as _, Reply};
use hp_net::world::{Kind, Outside, proxy};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

const FIRST: &str = "trojan://a@h.example:443?sni=old.example#A\ntrojan://b@h.example:443#B";
const SECOND: &str = "trojan://c@h.example:443#C\ntrojan://a@h.example:443?sni=new.example#A 2";

async fn ask(core: &TestCore, name: &str, params: Value) -> Value {
    match core.dispatch(ui_env(name, params)).await {
        Ok(Reply::Done(value)) => value,
        other => panic!("{name}: {other:?}"),
    }
}

/// A provider whose answer can be changed: its status, its headers and its list.
struct Provider {
    url: String,
    answer: Arc<Mutex<String>>,
}

impl Provider {
    async fn new(list: &str) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let answer = Arc::new(Mutex::new(String::new()));
        let told = Arc::clone(&answer);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = [0; 4096];
                let _ = stream.read(&mut request).await;
                let answer = told.lock().unwrap().clone();
                let _ = stream.write_all(answer.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });
        let provider = Self {
            url: format!("http://127.0.0.1:{port}/sub?token=s3cret"),
            answer,
        };
        provider.says("200 OK", list);
        provider
    }

    fn says(&self, status: &str, list: &str) {
        *self.answer.lock().unwrap() = format!(
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\
             profile-title: Provider\r\nprofile-update-interval: 6\r\n\
             subscription-userinfo: upload=1; download=2; total=30\r\n\r\n{list}",
            list.len()
        );
    }
}

/// `name, sni, gone` of every server, by name.
async fn servers(core: &TestCore) -> Vec<String> {
    let list = ask(core, "route_list", json!({})).await["items"].take();
    let cards = list.as_array().unwrap().iter();
    let cards = cards.filter(|card| card["kind"] == "xray");
    let told = |card: &Value| {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let gone = if card["is_gone"] == true {
            ", gone"
        } else {
            ""
        };
        format!(
            "{}, {}{gone}",
            text(&card["name"]),
            text(&card["cover"]["name"])
        )
    };
    let mut told: Vec<_> = cards.map(told).collect();
    told.sort();
    told
}

async fn refreshed(core: &TestCore, id: &Value) -> Value {
    ask(
        core,
        "subscription_refresh",
        json!({ "subscription_ids": [id] }),
    )
    .await;
    loop {
        let mut list = ask(core, "subscription_list", json!({})).await;
        if list["refreshing"].as_array().unwrap().is_empty() {
            return list["items"][0].take();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscription_brings_its_servers_and_keeps_them_fresh() {
    let core = test_core().await;
    let provider = Provider::new(FIRST).await;
    let added = ask(&core, "subscription_add", json!({ "url": provider.url })).await;
    assert_eq!(
        (&added["name"], &added["host"]),
        (&json!("Provider"), &json!("127.0.0.1"))
    );
    assert_eq!(
        (&added["routes"], &added["refresh_hours"]),
        (&json!(2), &json!(6))
    );
    assert_eq!(added["usage"], json!({ "used": 3, "total": 30 }));
    assert!(
        !added.to_string().contains("s3cret"),
        "the address is shown"
    );
    assert_eq!(servers(&core).await, ["A, old.example", "B, "]);

    let routes = ask(&core, "route_list", json!({})).await["items"].take();
    let routes = routes.as_array().unwrap();
    let used = routes.iter().find(|card| card["name"] == "A").unwrap()["id"].clone();
    let profile = json!({ "name": "Shop", "engine": "aliasmode", "route_ids": [used] });
    ask(&core, "profile_create", profile).await;

    // The settings of one server are new, another is gone, a third has come.
    provider.says("200 OK", SECOND);
    let card = refreshed(&core, &added["id"]).await;
    assert_eq!((&card["routes"], &card["gone"]), (&json!(3), &json!(1)));
    assert_eq!(servers(&core).await, ["A, new.example", "B, , gone", "C, "]);
    let same = ask(&core, "route_get", json!({ "route_id": used })).await;
    assert_eq!((&same["name"], &same["profiles"]), (&json!("A"), &json!(1)));

    // Whatever goes wrong, the servers stay.
    provider.says("403 Forbidden", "");
    let card = refreshed(&core, &added["id"]).await;
    assert_eq!(
        card["problem"],
        json!({ "problem": "refused", "status": 403 })
    );
    provider.says("200 OK", "<html>come later</html>");
    let card = refreshed(&core, &added["id"]).await;
    assert_eq!(card["problem"], json!({ "problem": "nothing" }));
    assert_eq!(servers(&core).await.len(), 3);
    provider.says("200 OK", FIRST);
    let card = refreshed(&core, &added["id"]).await;
    assert_eq!((&card["problem"], &card["gone"]), (&Value::Null, &json!(1)));

    // What came is taken, and nobody has to guess where the rest is.
    let unknown = FIRST.replace("trojan://b", "tuic://b:c");
    provider.says("200 OK", &unknown);
    let card = refreshed(&core, &added["id"]).await;
    let wanted = json!({ "problem": "unsupported", "count": 1 });
    assert_eq!((&card["problem"], &card["gone"]), (&wanted, &json!(2)));
    assert_eq!(card["fetched_at"], card["tried_at"]);
    assert_eq!(servers(&core).await[0], "A, old.example");

    // What a person has changed belongs to the person, and so does what is in use.
    let gone = json!({ "subscription_id": added["id"] });
    ask(&core, "subscription_delete", gone).await;
    assert_eq!(servers(&core).await, ["A, old.example"]);
    let left = ask(&core, "route_get", json!({ "route_id": used })).await;
    assert_eq!(left["subscription"], Value::Null);
    assert_eq!(
        ask(&core, "subscription_list", json!({})).await["items"],
        json!([])
    );
}

/// The last check of the proxy, once there is another one than `before`.
async fn checked(core: &TestCore, route: &Value, before: &Value) -> Value {
    ask(core, "route_check", json!({ "route_ids": [route] })).await;
    loop {
        let list = ask(core, "route_list", json!({})).await;
        if list["checking"] == json!([]) {
            let card = ask(core, "route_get", json!({ "route_id": route })).await;
            assert_ne!(card["last_check"], *before);
            return card["last_check"].clone();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A process that knows the old settings may still be at work.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_start_goes_by_the_new_settings_of_a_server() {
    let core = test_core().await;
    let outside = Outside::default();
    outside.exits_at(HOME.ip).await;
    let port = proxy(&outside, Kind::Socks5, "alice", "s3cret")
        .await
        .port();
    let server = |protocol: &str| format!("{protocol}://alice:s3cret@localhost:{port}#A");
    let provider = Provider::new(&server("http")).await;
    let added = ask(&core, "subscription_add", json!({ "url": provider.url })).await;
    let routes = ask(&core, "route_list", json!({})).await["items"].take();
    let mut routes = routes.as_array().unwrap().iter();
    let route = &routes.find(|card| card["name"] == "A").unwrap()["id"];
    let wrong = checked(&core, route, &Value::Null).await;
    assert_eq!(wrong["exit"], "unknown", "{wrong}");

    provider.says("200 OK", &server("socks5"));
    refreshed(&core, &added["id"]).await;
    let right = checked(&core, route, &wrong).await;
    assert_eq!(right["ip"], json!(HOME.ip), "{right}");

    provider.says("200 OK", FIRST);
    refreshed(&core, &added["id"]).await;
    is_asked_for(&core, "xray").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscription_that_gives_nothing_is_not_saved() {
    let core = test_core().await;
    let provider = Provider::new("<html>403</html>").await;
    let unknown = Provider::new("tuic://a:b@h.example:443#A").await;
    for (url, reason) in [
        (provider.url.as_str(), "subscription_nothing"),
        (unknown.url.as_str(), "subscription_unsupported"),
        ("https://proxy.example.com:443", "subscription_address"),
        ("http://127.0.0.1:1/sub", "subscription_network"),
    ] {
        let refused = core
            .dispatch(ui_env("subscription_add", json!({ "url": url })))
            .await;
        let refused = serde_json::to_value(refused.unwrap_err()).unwrap();
        assert!(refused.to_string().contains(reason), "{url}: {refused}");
        assert!(
            !refused.to_string().contains("token"),
            "the address is shown: {refused}"
        );
    }
    assert_eq!(
        ask(&core, "subscription_list", json!({})).await["items"],
        json!([])
    );
}
