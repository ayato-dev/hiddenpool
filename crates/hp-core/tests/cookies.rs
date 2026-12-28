//! Cookies of profiles, open and closed, with a made-up browser.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::Path;

use common::{TestCore, test_core, ui_env};
use hp_domain::command::{Caller, Command, CommandBus as _, Envelope, Reply};
use hp_domain::error::ErrorCode;
use hp_domain::id::RequestId;
use hp_domain::profile::EngineId;
use hp_domain::{AgentId, RouteId};
use hp_engines::Packages;
use serde_json::{Value, json};

struct Shop {
    core: TestCore,
    id: Value,
}

impl Shop {
    async fn new(kind: &str) -> Self {
        let core = test_core().await;
        let browser = Path::new(env!("CARGO_BIN_EXE_fake-browser"));
        let engines = core.dir.path().join(hp_engines::ENGINES);
        Packages::pretend_installed(&engines, &EngineId::ALIASMODE, "159.0", browser).unwrap();
        // Without a proxy: no site is visited, so nobody is asked about that.
        let new = json!({
            "name": "Shop", "engine": "aliasmode", "kind": kind, "route_ids": [RouteId::DIRECT],
        });
        let shop = Self {
            core,
            id: Value::Null,
        };
        let id = shop.ask("profile_create", new).await["profiles"][0]["id"].take();
        Self { id, ..shop }
    }

    async fn send(&self, caller: Caller, name: &str, params: Value) -> Result<Value, String> {
        let envelope = Envelope {
            request_id: RequestId::new(),
            command: Command::from_json(name, params, &caller).unwrap(),
            caller,
            confirmed: true,
        };
        match self.core.dispatch(envelope).await {
            Ok(Reply::Done(value)) => Ok(value),
            Ok(other) => panic!("{name}: {other:?}"),
            Err(error) => {
                let reason = error.message.args.get("reason").cloned();
                Err(reason.unwrap_or_else(|| error.code.as_str().to_owned()))
            }
        }
    }

    async fn ask(&self, name: &str, params: Value) -> Value {
        self.send(Caller::Ui, name, params).await.unwrap()
    }

    /// Something with the cookies of the profile.
    async fn cookies(&self, what: &str, mut params: Value) -> Result<Value, String> {
        params["profile_id"] = self.id.clone();
        let name = format!("cookie_{what}");
        self.send(Caller::Ui, &name, params).await
    }

    async fn names(&self) -> Vec<String> {
        let list = self.cookies("list", json!({})).await.unwrap();
        let list = list.as_array().unwrap();
        assert!(list.iter().all(|cookie| cookie.get("value").is_none()));
        let names = list.iter().map(|cookie| cookie["name"].as_str().unwrap());
        let mut names: Vec<String> = names.map(str::to_owned).collect();
        names.sort();
        names
    }

    async fn sessions(&self) -> Value {
        self.ask("session_list", json!({})).await
    }

    async fn launch(&self, caller: Caller, mode: &str) {
        let launch = json!({
            "profile_ids": [self.id], "allow_direct": true, "wait_s": 30, "launch_mode": mode,
        });
        let sessions = self.send(caller, "profile_launch", launch).await.unwrap();
        assert_eq!(sessions[0]["state"], "running", "{sessions}");
    }
}

fn text() -> String {
    json!([
        { "name": "sid", "value": "secret-1", "domain": ".example.com", "secure": true,
          "expirationDate": 4_000_000_000_i64 },
        // It would end with the browser that is opened for it.
        { "name": "short", "value": "2", "domain": "shop.example.com", "session": true },
        { "name": "other", "value": "3", "domain": "example.org" },
        { "name": "bad", "value": "4", "domain": "example.org" },
        { "value": "nameless" },
    ])
    .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_profile_gets_cookies_and_gives_them_back() {
    let shop = Shop::new("persistent").await;
    let put = shop.cookies("import", json!({ "text": text() })).await;
    assert_eq!(put.unwrap(), json!({ "count": 3, "skipped": 2 }));
    assert_eq!(shop.sessions().await, json!([]));
    assert_eq!(shop.names().await, ["other", "short", "sid"]);

    let export = json!({ "sites": ["example.com"], "format": "netscape" });
    let export = shop.cookies("export", export).await.unwrap();
    assert_eq!(export["count"], 2);
    let written = export["text"].as_str().unwrap();
    let sid = written.lines().find(|line| line.contains("sid")).unwrap();
    assert!(sid.starts_with(".example.com\tTRUE\t/\tTRUE\t") && sid.ends_with("\tsid\tsecret-1"));
    // No browser keeps a cookie for a hundred years.
    assert!(!written.contains("4000000000"));
    assert!(!written.contains("example.org"));

    // Only what belongs to the same sites makes room for the new.
    let new = r#"[{ "name": "new", "value": "5", "domain": "example.com" }]"#;
    let put = shop
        .cookies("import", json!({ "text": new, "replace": true }))
        .await;
    assert_eq!(put.unwrap()["count"], 1);
    assert_eq!(shop.names().await, ["new", "other"]);
    let cleared = shop
        .cookies("clear", json!({ "sites": ["example.org"] }))
        .await;
    assert_eq!(cleared.unwrap()["count"], 1);
    assert_eq!(shop.names().await, ["new"]);
}

/// The same frame inside other sites: each has a cookie of its own, and none becomes another.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_changes_one_site_leaves_the_others_as_they_are() {
    let shop = Shop::new("persistent").await;
    let chat = |value: &str, page: Option<&str>| {
        let partition = page.map(|page| json!({ "topLevelSite": page }));
        json!({ "name": "chat", "value": value, "domain": "chat.example", "secure": true,
            "partitionKey": partition })
    };
    let of_shop = json!({ "name": "sid", "value": "4", "domain": "shop.example" });
    let chats = [
        chat("1", None),
        chat("2", Some("https://a.example")),
        chat("3", Some("https://b.example")),
    ];
    let mut all = chats.to_vec();
    all.push(of_shop.clone());
    let put = shop.cookies("import", json!({ "text": json!(all).to_string() }));
    assert_eq!(put.await.unwrap(), json!({ "count": 4, "skipped": 0 }));
    let values = async || {
        let export = shop.cookies("export", json!({})).await.unwrap();
        let kept: Vec<Value> = serde_json::from_str(export["text"].as_str().unwrap()).unwrap();
        let told = kept.iter().map(|cookie| {
            let page = cookie["partitionKey"]["topLevelSite"].as_str();
            (
                cookie["value"].as_str().unwrap().to_owned(),
                page.map(str::to_owned),
            )
        });
        let mut told: Vec<_> = told.collect();
        told.sort();
        told
    };
    let page = |site: &str| Some(format!("https://{site}.example"));
    let chats = [
        ("1".to_owned(), None),
        ("2".to_owned(), page("a")),
        ("3".to_owned(), page("b")),
    ];
    let cleared = shop
        .cookies("clear", json!({ "sites": ["shop.example"] }))
        .await;
    assert_eq!(
        (cleared.unwrap(), values().await),
        (json!({ "count": 1 }), chats.to_vec())
    );
    let new = json!({ "text": json!([of_shop]).to_string(), "replace": true });
    shop.cookies("import", new).await.unwrap();
    assert_eq!(values().await[..3], chats);
    // The other format would make one cookie of all three.
    let lines = shop
        .cookies("export", json!({ "format": "netscape" }))
        .await;
    assert_eq!(lines.unwrap()["count"], 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn files_are_read_and_written() {
    let shop = Shop::new("persistent").await;
    let folder = tempfile::tempdir().unwrap();
    let (from, to) = (
        folder.path().join("in.json"),
        folder.path().join("out.json"),
    );
    std::fs::write(&from, text()).unwrap();
    let large = folder.path().join("large.json");
    let file = std::fs::File::create(&large).unwrap();
    file.set_len(17 << 20).unwrap();
    let nothing = shop.cookies("export", json!({ "path": to })).await;
    assert_eq!(nothing.unwrap_err(), "cookies_nothing");
    assert!(!to.exists());
    shop.cookies("import", json!({ "path": from }))
        .await
        .unwrap();
    let export = shop.cookies("export", json!({ "path": to })).await.unwrap();
    assert_eq!(export, json!({ "count": 3 }));
    assert!(std::fs::read_to_string(&to).unwrap().contains("secret-1"));
    // An agent gets them as text: it could write over any file of the person.
    std::fs::remove_file(&to).unwrap();
    let claude = Caller::Mcp {
        agent_id: AgentId::new(),
        name: "Claude".to_owned(),
    };
    let export = json!({ "profile_id": shop.id, "path": to });
    let refused = shop.send(claude.clone(), "cookie_export", export).await;
    assert_eq!(refused.unwrap_err(), "only_the_person");
    assert!(!to.exists());
    let export = json!({ "profile_id": shop.id });
    let export = shop.send(claude, "cookie_export", export).await.unwrap();
    assert!(export["text"].as_str().unwrap().contains("secret-1"));
    // Nobody can tell which folder is meant.
    let alone = json!({ "path": "cookies.txt" });
    let refused = shop.cookies("export", alone.clone()).await;
    assert_eq!(refused.unwrap_err(), "path_not_absolute");
    for (params, reason) in [
        (alone, "path_not_absolute"),
        (
            json!({ "path": folder.path().join("nowhere") }),
            "cookies_unreadable",
        ),
        (json!({ "path": large }), "cookies_unreadable"),
        (json!({ "text": "hello" }), "cookies_none"),
        (json!({}), "cookies_none"),
    ] {
        assert_eq!(shop.cookies("import", params).await.unwrap_err(), reason);
    }
}

/// The browser a person has opened has no channel, and it would not let another one in.
#[tokio::test(flavor = "multi_thread")]
async fn an_open_browser_is_asked_if_it_listens() {
    let shop = Shop::new("persistent").await;
    shop.launch(Caller::Ui, "normal").await;
    let refused = shop.cookies("list", json!({})).await.unwrap_err();
    assert_eq!(refused, ErrorCode::ProfileNotManaged.as_str());
    let stop = json!({ "profile_ids": [shop.id] });
    shop.ask("profile_stop", stop.clone()).await;
    while shop.sessions().await != json!([]) {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let claude = Caller::Mcp {
        agent_id: AgentId::new(),
        name: "Claude".to_owned(),
    };
    shop.launch(claude.clone(), "managed").await;
    let import = json!({ "profile_id": shop.id, "text": text() });
    let put = shop.send(claude.clone(), "cookie_import", import).await;
    assert_eq!(put.unwrap()["count"], 3);
    assert_eq!(shop.sessions().await[0]["hold"]["who"], "agent");
    // The person looks at them without taking the profile away.
    assert_eq!(shop.names().await.len(), 3);
    let take = json!({ "profile_id": shop.id, "is_taken": true });
    shop.ask("profile_take", take).await;
    let list = json!({ "profile_id": shop.id });
    let refused = shop.send(claude, "cookie_list", list).await.unwrap_err();
    assert_eq!(refused, ErrorCode::ProfileWithPerson.as_str());
}

/// The old ones are gone for a moment before the new ones come.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_breaks_a_change_off_gets_the_new_cookies_all_the_same() {
    let shop = Shop::new("persistent").await;
    let cookies = json!([
        { "name": "slow", "value": "1", "domain": "example.com", "expirationDate": 4_000_000_000_i64 },
        { "name": "other", "value": "2", "domain": "example.org", "expirationDate": 4_000_000_000_i64 },
    ]);
    let import = json!({ "text": cookies.to_string() });
    let new = json!([{ "name": "new", "value": "3", "domain": "example.com" }]);
    let change = json!({ "profile_id": shop.id, "text": new.to_string(), "replace": true });
    let is_empty = || {
        let kept = shop
            .core
            .dir
            .path()
            .join("profiles")
            .join(shop.id.as_str().unwrap());
        let kept = std::fs::read_to_string(kept.join("browser/cookies.json"));
        kept.is_ok_and(|kept| kept.contains("other") && !kept.contains("slow"))
    };
    let until_empty = async || {
        while !is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };

    // The person closes the browser that is open aside for it.
    shop.cookies("import", import.clone()).await.unwrap();
    let ids = json!({ "profile_ids": [shop.id] });
    let stop = async {
        until_empty().await;
        shop.ask("profile_stop", ids.clone()).await;
    };
    let changes = shop.send(Caller::Ui, "cookie_import", change.clone());
    let (changed, ()) = tokio::join!(changes, stop);
    assert_eq!(changed.unwrap_err(), "cookies_not_opened");
    assert_eq!(shop.names().await, ["new", "other"]);

    // The person takes the profile from an agent.
    shop.cookies("import", import).await.unwrap();
    let claude = Caller::Mcp {
        agent_id: AgentId::new(),
        name: "Claude".to_owned(),
    };
    shop.launch(claude.clone(), "managed").await;
    let take = json!({ "profile_id": shop.id, "is_taken": true });
    let take = async {
        until_empty().await;
        shop.ask("profile_take", take).await;
    };
    let (changed, ()) = tokio::join!(shop.send(claude, "cookie_import", change), take);
    assert_eq!(changed.unwrap_err(), ErrorCode::ProfileWithPerson.as_str());
    for _ in 0..200 {
        if shop.names().await == ["new", "other"] {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("there is {:?}", shop.names().await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_goes_on_with_its_tabs_after_somebody_has_looked_at_its_cookies() {
    let shop = Shop::new("persistent").await;
    shop.names().await;
    let profiles = shop.core.dir.path().join("profiles");
    let sessions = profiles.join(shop.id.as_str().unwrap());
    let sessions = sessions.join("browser/Default/Sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(sessions.join("Session_7"), "twenty tabs").unwrap();
    shop.cookies("import", json!({ "text": text() }))
        .await
        .unwrap();
    assert_eq!(shop.names().await.len(), 3);
    let kept: Vec<_> = std::fs::read_dir(&sessions).unwrap().collect();
    assert_eq!(kept.len(), 1);
    let tabs = std::fs::read_to_string(sessions.join("Session_7")).unwrap();
    assert_eq!(tabs, "twenty tabs");
}

/// The proxy takes the call and never answers.
#[tokio::test(flavor = "multi_thread")]
async fn work_with_cookies_can_be_given_up_while_the_proxy_is_silent() {
    let shop = Shop::new("persistent").await;
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let list = json!({ "text": format!("socks5://{}", silent.local_addr().unwrap()) });
    let route = shop.ask("route_import", list).await["lines"][0]["route_id"].take();
    let ids = json!([shop.id]);
    let give = json!({ "profile_ids": ids, "route_ids": [route] });
    shop.ask("route_distribute", give).await;
    let stop = async {
        while shop.sessions().await == json!([]) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let since = std::time::Instant::now();
        shop.ask("profile_stop", json!({ "profile_ids": ids }))
            .await;
        while shop.sessions().await != json!([]) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        since.elapsed()
    };
    let import = shop.cookies("import", json!({ "text": text() }));
    let (put, took) = tokio::join!(import, stop);
    assert_eq!(put.unwrap_err(), "cookies_not_opened");
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
}

/// Its browsers may outlive the program, but not one that is open only for the cookies.
#[tokio::test(flavor = "multi_thread")]
async fn the_program_ends_after_a_change_of_cookies() {
    let shop = Shop::new("persistent").await;
    let keep = json!({ "file": { "app": { "keep_browsers_on_exit": true } } });
    shop.ask("settings_general_set", keep).await;
    let cookies = json!([
        { "name": "slow", "value": "1", "domain": "example.com", "expirationDate": 4_000_000_000_i64 },
        { "name": "other", "value": "2", "domain": "example.org", "expirationDate": 4_000_000_000_i64 },
    ]);
    let import = json!({ "text": cookies.to_string() });
    shop.cookies("import", import).await.unwrap();
    let id = shop.id.as_str().unwrap();
    let kept = shop.core.dir.path().join("profiles").join(id);
    let kept = kept.join("browser/cookies.json");
    let quits = async {
        while std::fs::read_to_string(&kept).unwrap().contains("slow") {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let quit = ui_env("app_quit", json!({}));
        shop.core.dispatch(quit).await.unwrap();
        let ends = shop.core.shutdown_signal().wait();
        let ended = tokio::time::timeout(std::time::Duration::from_secs(20), ends).await;
        ended.unwrap();
        std::fs::read_to_string(&kept).unwrap()
    };
    let new = json!([{ "name": "new", "value": "3", "domain": "example.com" }]);
    let change = json!({ "text": new.to_string(), "replace": true });
    let (_, kept) = tokio::join!(shop.cookies("import", change), quits);
    assert!(kept.contains("other") && kept.contains("new"), "{kept}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_that_keeps_nothing_takes_no_cookies() {
    let shop = Shop::new("disposable").await;
    let refused = shop.cookies("import", json!({ "text": text() })).await;
    assert_eq!(refused.unwrap_err(), "cookies_disposable");
}
