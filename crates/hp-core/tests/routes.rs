//! Saved proxies: their commands, and profiles that go through them.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use common::{TestCore, core_after, core_in, env_for, test_core, ui_env};
use hp_core::TestHooks;
use hp_domain::command::{Caller, Command, CommandBus as _, Envelope, Reply};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::event::CoreEvent;
use hp_domain::route::xray::{Browser, Carrier, Cover, Server, Speech};
use hp_domain::route::{Way, parse_conf};
use hp_domain::{AgentId, RouteId};
use serde_json::{Value, json};

async fn ask(core: &TestCore, name: &str, params: Value) -> Result<Value, CommandError> {
    match core.dispatch(ui_env(name, params)).await? {
        Reply::Done(value) => Ok(value),
        Reply::Started(started) => panic!("{name} takes long: {started:?}"),
    }
}

async fn import(core: &TestCore, text: &str) -> Vec<Value> {
    let answer = ask(core, "route_import", json!({ "text": text }))
        .await
        .unwrap();
    answer["lines"].as_array().unwrap().clone()
}

async fn routes(core: &TestCore) -> Vec<Value> {
    let answer = ask(core, "route_list", json!({})).await.unwrap();
    answer["items"].as_array().unwrap().clone()
}

fn results(lines: &[Value]) -> Vec<&str> {
    lines
        .iter()
        .map(|line| line["result"].as_str().unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_route_leaves_nothing_on_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logs/workers");
    let tor = dir.path().join("tor").join(RouteId::new().to_string());
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::create_dir_all(&tor).unwrap();
    let log = |name: String| {
        let file = logs.join(name);
        std::fs::write(&file, "the network is up").unwrap();
        file
    };
    let left = log(format!("{}.2026-12-01.log", RouteId::new()));
    let kept = [
        log(format!("{}.2026-12-01.log", RouteId::DIRECT)),
        log("notes.txt".to_owned()),
    ];
    let _core = core_in(dir, TestHooks::default()).await;
    for _ in 0..500 {
        if !left.exists() && !tor.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!left.exists() && !tor.exists());
    assert!(kept.iter().all(|file| file.exists()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_is_added_once() {
    let core = test_core().await;
    let text = "# from the shop\n\
        socks5://alice:s3cret@1.1.1.1:1080#DE\n\
        1.1.1.1:1080:alice:s3cret\n\
        1.1.1.1:1080:bob:s3cret\n\
        1.2.3.4:80:5.6.7.8:90\n\
        rubbish\n\
        2.2.2.2:8080";
    let mut events = core.subscribe();
    let looked = ask(
        &core,
        "route_import",
        json!({ "text": text, "dry_run": true }),
    )
    .await;
    let looked = looked.unwrap();
    assert!(!looked.to_string().contains("s3cret"), "{looked}");
    assert_eq!(routes(&core).await.len(), 1, "only the direct one");
    while let Ok(event) = events.try_recv() {
        assert_ne!(event, CoreEvent::RoutesChanged, "nothing is saved yet");
    }

    let lines = import(&core, text).await;
    assert_eq!(
        results(&lines),
        ["new", "repeated", "new", "unclear", "bad", "new"]
    );
    assert_eq!(lines[1]["of_line"], 2);
    assert_eq!(lines[4]["problem"], "form");
    assert_eq!(events.recv().await.unwrap(), CoreEvent::RoutesChanged);
    let all = routes(&core).await;
    let mut names: Vec<_> = all
        .iter()
        .map(|route| route["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["1.1.1.1:1080", "2.2.2.2:8080", "DE", "Direct"]);
    assert!(!json!(all).to_string().contains("s3cret"));

    let again = import(&core, text).await;
    assert_eq!(
        results(&again),
        ["known", "repeated", "known", "unclear", "bad", "known"]
    );
    assert_eq!(again[0]["route_id"], lines[0]["route_id"]);
    assert_eq!(routes(&core).await.len(), 4);

    let params = json!({ "text": "1.2.3.4:80:5.6.7.8:90\n3.3.3.3:80\n4.4.4.4:80",
        "unclear": "login_first", "name_prefix": "DE", "protocol": { "protocol": "http" } });
    let named = ask(&core, "route_import", params).await.unwrap();
    assert_eq!(named["lines"][0]["host"], "5.6.7.8");
    assert_eq!(named["lines"][0]["protocol"], "http");
    let mut names: Vec<_> = routes(&core)
        .await
        .iter()
        .map(|r| r["name"].to_string())
        .collect();
    names.retain(|name| name.starts_with("\"DE "));
    names.sort_unstable();
    assert_eq!(names, ["\"DE 1\"", "\"DE 2\"", "\"DE 3\""]);
}

/// What a person may paste by mistake: ten thousand lines with repeats and rubbish.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_list_is_read_quickly() {
    let core = test_core().await;
    let line = |number: usize| match number % 4 {
        0 => "?????".to_owned(),
        1 => "10.0.0.1:80:same:same".to_owned(),
        _ => format!(
            "10.{}.{}.1:80:user{number}:pass",
            number / 250,
            number % 250
        ),
    };
    let text = (0..10_000).map(line).collect::<Vec<_>>().join("\n");
    let started = std::time::Instant::now();
    let lines = import(&core, &text).await;
    let count = |wanted: &str| {
        results(&lines)
            .iter()
            .filter(|result| **result == wanted)
            .count()
    };
    assert_eq!(
        (count("new"), count("repeated"), count("bad")),
        (5001, 2499, 2500)
    );
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    let refused = ask(
        &core,
        "route_import",
        json!({ "text": format!("{text}\n1.1.1.1:1") }),
    )
    .await;
    let refused = refused.unwrap_err();
    assert_eq!(refused.message.args["reason"], "too_many_lines");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_vpn_is_made_of_its_parts() {
    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    let core = test_core().await;
    let conf = format!(
        "[Interface]\nPrivateKey = {KEY}\nAddress = 10.0.0.2/32\n[Peer]\nPublicKey = {KEY}\n\
         Endpoint = vpn.example.com:51820\nAllowedIPs = 0.0.0.0/0\n"
    );
    let tunnel = parse_conf(&conf).unwrap();
    let server = Server {
        speech: Speech::Trojan,
        host: "203.0.113.5".parse().unwrap(),
        port: 443.try_into().unwrap(),
        carrier: Carrier::Raw,
        cover: Cover::Tls {
            name: "a.example".into(),
            browser: Browser::default(),
            alpn: Vec::new(),
            ech: String::new(),
            pin: String::new(),
            checked_name: String::new(),
        },
    };
    let make = async |way: &Way, password: &str| {
        let mut params = serde_json::to_value(way).unwrap();
        params["password"] = password.into();
        ask(&core, "route_create", params).await
    };
    let keys = tunnel.keys;
    let (tunnel, server) = (Way::Tunnel(tunnel.tunnel), Way::Xray(Box::new(server)));
    make(&tunnel, keys.expose()).await.unwrap();
    make(&server, "secret").await.unwrap();
    // Without their keys they lead nowhere.
    for way in [&tunnel, &server] {
        let refused = make(way, "").await.unwrap_err();
        assert_eq!(refused.message.args["reason"], "vpn_key");
    }
    // The third is the direct way, which is always there.
    assert_eq!(routes(&core).await.len(), 3);
}

/// Whoever runs a VPN changes its disguise and keeps its keys.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_file_of_a_saved_vpn_brings_its_new_settings() {
    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    let core = test_core().await;
    let conf = |more: &str| {
        format!(
            "[Interface]\nPrivateKey = {KEY}\nAddress = 10.0.0.2/32\n{more}[Peer]\n\
             PublicKey = {KEY}\nEndpoint = vpn.example.com:51820\nAllowedIPs = 0.0.0.0/0\n"
        )
    };
    let first = import(&core, &conf("")).await;
    assert_eq!(results(&first), ["new"]);
    let id = &first[0]["route_id"];
    assert_eq!(results(&import(&core, &conf("")).await), ["known"]);

    let hidden = conf("DNS = 10.0.0.1\nJc = 4\nJmin = 40\nJmax = 70\n");
    let saved = async || {
        let route = ask(&core, "route_get", json!({ "route_id": id })).await;
        route.unwrap()
    };
    let look = json!({ "text": hidden, "dry_run": true });
    let looked = ask(&core, "route_import", look).await.unwrap();
    assert_eq!(looked["lines"][0]["result"], "renewed");
    assert_eq!(saved().await["mask"], Value::Null, "nothing is changed yet");

    let renewed = import(&core, &hidden).await;
    assert_eq!(
        (&renewed[0]["result"], &renewed[0]["route_id"]),
        (&json!("renewed"), id)
    );
    assert_eq!(saved().await["dns"], json!(["10.0.0.1"]));
    assert_eq!(saved().await["mask"]["junk_count"], 4);
    assert_eq!(saved().await["password"], "set");
    // The other is the direct way.
    assert_eq!(routes(&core).await.len(), 2);
    assert_eq!(results(&import(&core, &hidden).await), ["known"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_is_made_changed_and_removed() {
    let core = test_core().await;
    let proxy = json!({ "kind": "proxy", "protocol": "socks5", "host": "Proxy.Example.com",
        "port": 1080, "login": "alice", "password": "s3cret", "name": "NL" });
    let made = ask(&core, "route_create", proxy.clone()).await.unwrap();
    assert_eq!(
        (&made["host"], &made["password"]),
        (&json!("proxy.example.com"), &json!("set"))
    );
    let taken = ask(&core, "route_create", proxy).await.unwrap_err();
    assert_eq!(taken.message.args["reason"], "name_taken");
    for (wrong, reason) in [
        (
            json!({ "protocol": "socks4", "password": "p" }),
            "proxy_password_not_used",
        ),
        (
            json!({ "protocol": "shadowsocks", "cipher": "aes-256-gcm" }),
            "proxy_password_missing",
        ),
        (json!({ "protocol": "http", "login": "a:b" }), "proxy_login"),
    ] {
        let mut params = json!({ "kind": "proxy", "host": "h.example", "port": 1 });
        params
            .as_object_mut()
            .unwrap()
            .extend(wrong.as_object().unwrap().clone());
        let refused = ask(&core, "route_create", params).await.unwrap_err();
        assert_eq!(refused.message.args["reason"], reason);
    }

    let id = &made["id"];
    let link = json!({ "route_id": id, "with_password": true });
    let link = ask(&core, "route_link", link).await.unwrap();
    assert_eq!(
        link["link"],
        "socks5://alice:s3cret@proxy.example.com:1080#NL"
    );
    let open = ask(&core, "route_link", json!({ "route_id": id }))
        .await
        .unwrap();
    assert_eq!(open["link"], "socks5://proxy.example.com:1080#NL");
    let outside = Command::from_json("route_link", json!({ "route_id": id }), &Caller::Cli);
    assert!(outside.is_err(), "the password is for the interface only");

    // The kept password is too much for SOCKS4.
    let way = json!({ "kind": "proxy", "protocol": "socks4", "host": "h.example", "port": 1 });
    let refused = ask(&core, "route_update", json!({ "route_id": id, "way": way })).await;
    assert_eq!(
        refused.unwrap_err().message.args["reason"],
        "proxy_password_not_used"
    );
    let update = json!({ "route_id": id, "way": way, "password": "" });
    let changed = ask(&core, "route_update", update).await.unwrap();
    assert_eq!(
        (&changed["name"], &changed["password"]),
        (&json!("NL"), &json!("none"))
    );

    let card = json!({ "name": "Shop", "engine": "aliasmode", "route_ids": [id] });
    let card = ask(&core, "profile_create", card).await.unwrap()["profiles"][0].take();
    assert_eq!(card["route_id"], *id);
    let busy = ask(&core, "route_delete", json!({ "route_ids": [id] }))
        .await
        .unwrap_err();
    assert_eq!(busy.code, ErrorCode::RouteInUse);
    let direct = "00000000-0000-0000-0000-000000000001";
    let params = json!({ "route_ids": [id], "reassign_to": direct });
    ask(&core, "route_delete", params).await.unwrap();
    let card = ask(&core, "profile_get", json!({ "profile_id": card["id"] }))
        .await
        .unwrap();
    assert_eq!(card["route_id"], direct);
}

/// Whoever may change a proxy could otherwise have its password sent to a server of their own.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_moves_a_proxy_only_with_its_password() {
    let core = test_core().await;
    let proxy = json!({ "kind": "proxy", "protocol": "socks5", "host": "proxy.example.com",
        "port": 1080, "login": "alice", "password": "s3cret" });
    let id = ask(&core, "route_create", proxy).await.unwrap()["id"].take();
    let caller = Caller::Mcp {
        agent_id: AgentId::new(),
        name: "Claude".to_owned(),
    };
    let change = async |caller: &Caller, change: Value| {
        let mut params = json!({ "route_id": id });
        let way = json!({ "kind": "proxy", "protocol": "socks5", "host": "proxy.example.com",
            "port": 1080, "login": "alice" });
        params["way"] = way;
        for (key, value) in change.as_object().unwrap() {
            params["way"][key] = value.clone();
        }
        if let Some(password) = params["way"].as_object_mut().unwrap().remove("password") {
            params["password"] = password;
        }
        let envelope = Envelope {
            confirmed: true,
            ..env_for(caller.clone(), "route_update", params)
        };
        core.dispatch(envelope).await
    };
    for elsewhere in [json!({ "host": "203.0.113.5" }), json!({ "port": 1081 })] {
        let refused = change(&caller, elsewhere.clone()).await.unwrap_err();
        assert_eq!(refused.message.args["reason"], "proxy_password_missing");
        let mut whole = elsewhere;
        whole["password"] = json!("another");
        change(&caller, whole).await.unwrap();
    }
    // What stays at its place keeps its password, and the person may move it as it is.
    let there = json!({ "port": 1081, "protocol": "http" });
    change(&caller, there).await.unwrap();
    change(&Caller::Ui, json!({})).await.unwrap();
    let link = json!({ "route_id": id, "with_password": true });
    let link = ask(&core, "route_link", link).await.unwrap()["link"].take();
    let wanted = "socks5://alice:another@proxy.example.com:1080#proxy.example.com%3A1080";
    assert_eq!(link, wanted);
}

/// In a chain the first proxy hears the password of the second one.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_puts_no_password_behind_another_proxy() {
    let core = test_core().await;
    let proxy = |host: &str, password: &str| {
        json!({ "kind": "proxy", "protocol": "socks5", "host": host, "port": 1080,
            "login": "alice", "password": password })
    };
    let mut ids = Vec::new();
    for params in [
        proxy("open.example.com", ""),
        proxy("kept.example.com", "s3cret"),
        proxy("last.example.com", ""),
    ] {
        let created = ask(&core, "route_create", params).await;
        ids.push(created.unwrap()["id"].take());
    }
    let [open, kept, last] = &ids[..] else {
        panic!("{ids:?}");
    };
    let as_agent = async |command: &str, params: Value| {
        let caller = Caller::Mcp {
            agent_id: AgentId::new(),
            name: "Agent".to_owned(),
        };
        let envelope = Envelope {
            confirmed: true,
            ..env_for(caller, command, params)
        };
        match core.dispatch(envelope).await {
            Ok(Reply::Done(card)) => Ok(card),
            Ok(other) => panic!("{other:?}"),
            Err(error) => Err(error.message.args["detail"].clone()),
        }
    };
    let chain = |hops: &[&Value]| json!({ "kind": "chain", "name": "Pair", "hops": hops });
    let refused = as_agent("route_create", chain(&[open, kept])).await;
    assert!(refused.unwrap_err().contains("only the person"));
    // The password goes to its own proxy before anything else hears it.
    let pair = as_agent("route_create", chain(&[kept, last])).await;
    let pair = pair.unwrap()["id"].take();
    let change = |id: &Value, way: Value| json!({ "route_id": id, "way": way });
    let turned = change(&pair, json!({ "kind": "chain", "hops": [last, kept] }));
    let refused = as_agent("route_update", turned.clone()).await;
    assert!(refused.unwrap_err().contains("only the person"));

    // The person may, and then the first proxy stays where it is.
    ask(&core, "route_update", turned).await.unwrap();
    let way = |host: &str| {
        json!({ "kind": "proxy", "protocol": "socks5", "host": host, "port": 1080,
            "login": "alice" })
    };
    let refused = as_agent("route_update", change(last, way("own.example.com"))).await;
    assert!(refused.unwrap_err().contains("only the person"));
    // Nor by way of another kind, which has no place to compare.
    let detour = json!({ "kind": "tor" });
    let refused = as_agent("route_update", change(last, detour)).await;
    assert!(refused.unwrap_err().contains("different proxies"));
    as_agent("route_update", change(open, way("own.example.com")))
        .await
        .unwrap();
}

/// Whoever opens the keychain may find that the key is not there any more.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_is_asked_for_again_may_turn_out_to_be_lost() {
    let core = test_core().await;
    import(&core, "socks5://alice:secret@proxy.example.com:1080").await;
    let key = async |core: &TestCore| {
        let mut list = ask(core, "route_list", json!({})).await.unwrap();
        list["key"].take()
    };
    let ask_again = async |core: &TestCore| ask(core, "vault_open", json!({})).await;
    let TestCore { dir, keychain, .. } = core;
    keychain.is_locked.store(true, Ordering::Relaxed);
    let core = core_after(dir, keychain).await;
    assert_eq!(key(&core).await, "refused");
    let refused = ask_again(&core).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::VaultLocked);

    core.keychain.is_locked.store(false, Ordering::Relaxed);
    core.keychain.forget();
    let mut events = core.subscribe();
    ask_again(&core).await.unwrap();
    while events.recv().await.unwrap() != CoreEvent::RoutesChanged {}
    assert_eq!(key(&core).await, "lost");
}

#[tokio::test(flavor = "multi_thread")]
async fn proxies_are_given_out_in_turn_and_taken_back() {
    let core = test_core().await;
    let lines = import(&core, "1.1.1.1:80\n2.2.2.2:80").await;
    let given: Vec<_> = lines.iter().map(|line| line["route_id"].clone()).collect();
    let made = json!({ "name": "P", "count": 5, "engine": "aliasmode", "route_ids": given });
    let made = ask(&core, "profile_create", made).await.unwrap();
    let of = |answer: &Value| -> Vec<Value> {
        let profiles = answer["profiles"].as_array().unwrap().iter();
        profiles.map(|card| card["route_id"].clone()).collect()
    };
    assert_eq!(
        of(&made),
        [0, 1, 0, 1, 0].map(|index: usize| given[index].clone())
    );
    let used: Vec<_> = routes(&core)
        .await
        .iter()
        .map(|r| r["profiles"].as_u64().unwrap())
        .collect();
    assert_eq!(used.iter().sum::<u64>(), 5);

    let ids: Vec<_> = made["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].clone())
        .collect();
    let direct = json!("00000000-0000-0000-0000-000000000001");
    let params = json!({ "profile_ids": ids, "route_ids": [direct] });
    let before = ask(&core, "route_distribute", params).await.unwrap();
    let now = |core| async move { ask(core, "profile_list", json!({})).await.unwrap() };
    let list = now(&core).await;
    assert!(
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|card| card["route_id"] == direct)
    );
    ask(
        &core,
        "profile_revert",
        json!({ "profiles": before["profiles"], "parts": ["route"] }),
    )
    .await
    .unwrap();
    let list = now(&core).await;
    assert!(
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|card| card["route_id"] != direct)
    );
    for wrong in [json!([]), json!(["11111111-1111-4111-8111-111111111111"])] {
        let params = json!({ "profile_ids": ids, "route_ids": wrong });
        assert!(ask(&core, "route_distribute", params).await.is_err());
    }
}
