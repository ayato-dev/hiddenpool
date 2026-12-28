//! Saved proxies and their passwords.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use std::sync::Arc;
use std::sync::atomic::Ordering;

use hp_domain::backup::CopyKind;
use hp_domain::command::routes::KeyState;
use hp_domain::profile::RouteName;
use hp_domain::route::tor::{Bridges, Tor, TorProblem};
use hp_domain::route::{
    Bare, CheckReport, DatagramCheck, Exit, FullWay, Line, Listed, Password, PasswordState,
    Protocol, ProxyProblem, Way, WayProblem, parse_conf, parse_line,
};
use hp_domain::settings::Settings;
use hp_domain::subscription::Usage;
use hp_domain::{RouteId, SubscriptionId, SystemClock};
use hp_platform::keychain::Keychain;
use hp_platform::test_support::MemoryKeychain;
use hp_store::{
    Fetched, NewRoute, RouteEdit, Store, StoreError, Vault, copies, forget_key, want_back,
};
use tempfile::TempDir;

struct Setup {
    dir: TempDir,
    store: Store,
    vault: Vault,
    keychain: Arc<MemoryKeychain>,
}

async fn setup() -> Setup {
    let keychain = Arc::new(MemoryKeychain::default());
    again(tempfile::tempdir().unwrap(), keychain).await
}

async fn again(dir: TempDir, keychain: Arc<MemoryKeychain>) -> Setup {
    let store = Store::open(dir.path(), Arc::new(SystemClock))
        .await
        .unwrap();
    let vault = Vault::new(store.clone(), keychain.clone(), "0123456789abcdef");
    Setup {
        dir,
        store,
        vault,
        keychain,
    }
}

fn new(line: &str) -> NewRoute {
    let Line::Proxy(listed) = parse_line(line, &Protocol::Unknown) else {
        return NewRoute {
            name: None,
            way: Way::Direct,
            password: Password::default(),
        };
    };
    NewRoute {
        name: listed.name.map(|name| RouteName::new(&name).unwrap()),
        way: Way::Proxy(listed.proxy),
        password: listed.password,
    }
}

fn chain(name: &str, hops: &[RouteId]) -> NewRoute {
    NewRoute {
        name: Some(RouteName::new(name).unwrap()),
        way: Way::Chain {
            hops: hops.to_vec(),
        },
        password: Password::default(),
    }
}

#[tokio::test]
async fn a_password_is_kept_encrypted_and_comes_back() {
    let setup = setup().await;
    let key = setup.vault.key().await.unwrap();
    let lines = ["socks5://alice:s3cret-word@1.1.1.1:1080#DE", "2.2.2.2:80"];
    let routes = setup.store.routes();
    let added = routes
        .add(lines.map(new).into(), Some(key.clone()))
        .await
        .unwrap();
    let states = [added[0].password, added[1].password];
    assert_eq!(states, [PasswordState::Set, PasswordState::None]);
    assert_eq!(added[1].name.as_str(), "2.2.2.2:80");
    let hops = routes.full_way(added[0].id, Some(key)).await.unwrap();
    assert_eq!(hops.proxies()[0].password.expose(), "s3cret-word");
    assert_eq!(hops.proxies()[0].proxy.login, "alice");
    assert!(
        routes
            .full_way(RouteId::DIRECT, None)
            .await
            .unwrap()
            .proxies()
            .is_empty()
    );

    // Nothing on the disk gives the password away.
    let Setup {
        dir,
        store,
        keychain,
        ..
    } = setup;
    store.close().await.unwrap();
    for file in std::fs::read_dir(dir.path()).unwrap() {
        let path = file.unwrap().path();
        if path.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            let word = b"s3cret-word";
            assert!(
                !bytes.windows(word.len()).any(|part| part == word),
                "{path:?}"
            );
        }
    }
    let setup = again(dir, keychain).await;
    let key = setup.vault.key().await.unwrap();
    let hops = setup
        .store
        .routes()
        .full_way(added[0].id, Some(key))
        .await
        .unwrap();
    assert_eq!(hops.proxies()[0].password.expose(), "s3cret-word");
}

/// The copy in the place of the database knows of no secret, and the database it has replaced waits
/// to come back.
#[tokio::test]
async fn an_older_copy_does_not_cost_the_passwords_of_a_newer_one() {
    let Setup {
        dir,
        store,
        vault,
        keychain,
    } = setup().await;
    store.back_up(dir.path(), CopyKind::Daily).await.unwrap();
    let key = vault.key().await.unwrap();
    let line = vec![new("a:s3cret-word@198.51.100.1:80")];
    let added = store.routes().add(line, Some(key)).await.unwrap();
    let mut setup = Setup {
        dir,
        store,
        vault,
        keychain,
    };
    for kind in [CopyKind::Daily, CopyKind::PreRestore] {
        let Setup {
            dir,
            store,
            keychain,
            ..
        } = setup;
        store.close().await.unwrap();
        let copies = copies(dir.path());
        let copy = copies.iter().find(|copy| copy.kind == kind).unwrap();
        want_back(dir.path(), &copy.name).unwrap();
        setup = again(dir, keychain).await;
        setup.vault.key().await.unwrap();
    }
    let key = setup.vault.key().await.unwrap();
    let way = setup.store.routes().full_way(added[0].id, Some(key)).await;
    let way = way.unwrap();
    assert_eq!(way.proxies()[0].password.expose(), "s3cret-word");
}

#[tokio::test]
async fn without_the_key_the_passwords_are_asked_for_again() {
    let Setup {
        dir,
        store,
        vault,
        keychain,
    } = setup().await;
    let state = vault.state().await.unwrap();
    assert_eq!(state, KeyState::Known, "there are no secrets yet");
    let key = vault.key().await.unwrap();
    let added = store
        .routes()
        .add(vec![new("a:b@1.1.1.1:80")], Some(key))
        .await
        .unwrap();
    store.close().await.unwrap();
    keychain.forget();

    let Setup {
        store,
        vault,
        keychain,
        ..
    } = again(dir, keychain).await;
    assert_eq!(vault.state().await.unwrap(), KeyState::Lost);
    assert!(matches!(
        vault.key().await,
        Err(StoreError::VaultKeyMissing)
    ));
    // The key of another database is no better than none.
    let name = "HiddenPool vault-dek-0123456789abcdef-v1";
    keychain
        .write(name, &hp_domain::Secret::new(vec![7; 32]))
        .unwrap();
    assert!(matches!(
        vault.key().await,
        Err(StoreError::VaultKeyMissing)
    ));

    vault.reset().await.unwrap();
    let card = store.routes().get(added[0].id).await.unwrap();
    assert_eq!(card.password, PasswordState::Lost);
    let key = vault.key().await.unwrap();
    let lost = store.routes().full_way(card.id, Some(key.clone())).await;
    assert!(matches!(lost, Err(StoreError::PasswordLost(_))));
    let edit = RouteEdit {
        password: Some(Password::new("again".to_owned())),
        ..RouteEdit::default()
    };
    let card = store
        .routes()
        .update(card.id, edit, Some(key.clone()))
        .await
        .unwrap();
    assert_eq!(card.password, PasswordState::Set);
    let hops = store.routes().full_way(card.id, Some(key)).await.unwrap();
    assert_eq!(hops.proxies()[0].password.expose(), "again");
}

/// The portable version is carried about, and a drive gets another letter.
#[tokio::test]
async fn the_passwords_open_wherever_the_folder_goes() {
    let Setup {
        dir: _dir,
        store,
        vault,
        keychain,
    } = setup().await;
    let key = vault.key().await.unwrap();
    let route = vec![new("a:b@1.1.1.1:80")];
    let added = store.routes().add(route, Some(key)).await.unwrap();
    let entry = |place: &str| format!("HiddenPool vault-dek-{place}-v1");
    // Somebody else's data were there before.
    let foreign = hp_domain::Secret::new(vec![7; 32]);
    let taken = entry("taken");
    keychain.write(&taken, &foreign).unwrap();
    for place in ["free", "taken"] {
        let vault = Vault::new(store.clone(), keychain.clone(), place);
        assert_eq!(vault.state().await.unwrap(), KeyState::Known, "{place}");
        let key = vault.key().await.unwrap();
        let way = store.routes().full_way(added[0].id, Some(key)).await;
        assert_eq!(way.unwrap().proxies()[0].password.expose(), "b");
    }
    let kept = keychain.read(&taken).unwrap().unwrap();
    assert_eq!(kept.expose(), foreign.expose());

    // The folder was copied, and the first one goes with its key.
    forget_key(&*keychain, "0123456789abcdef").unwrap();
    let vault = Vault::new(store, keychain, "free");
    assert_eq!(vault.state().await.unwrap(), KeyState::Known);
}

/// Whoever takes a locked keychain for a lost key deletes all the passwords.
#[tokio::test]
async fn a_locked_keychain_is_no_lost_key() {
    let Setup {
        dir,
        store,
        vault,
        keychain,
    } = setup().await;
    let key = vault.key().await.unwrap();
    let route = vec![new("a:b@1.1.1.1:80")];
    let added = store.routes().add(route, Some(key)).await.unwrap();
    store.close().await.unwrap();

    keychain.is_locked.store(true, Ordering::Relaxed);
    let Setup {
        store,
        vault,
        keychain,
        ..
    } = again(dir, keychain).await;
    assert_eq!(vault.state().await.unwrap(), KeyState::Refused);
    // Nobody is asked again only because somebody looks at the list.
    keychain.is_locked.store(false, Ordering::Relaxed);
    assert_eq!(vault.state().await.unwrap(), KeyState::Refused);
    let key = vault.key().await.unwrap();
    assert_eq!(vault.state().await.unwrap(), KeyState::Known);
    let way = store.routes().full_way(added[0].id, Some(key)).await;
    assert_eq!(way.unwrap().proxies()[0].password.expose(), "b");
}

#[tokio::test]
async fn names_are_unique_and_numbered_only_in_lists() {
    let setup = setup().await;
    let routes = setup.store.routes();
    let line = || new("http://1.1.1.1:80#DE");
    routes.add(vec![line()], None).await.unwrap();
    let refused = routes.add(vec![new("http://2.2.2.2:80#de")], None).await;
    assert!(matches!(refused, Err(StoreError::NameTaken(_))));
    let listed = vec![line(), line(), new("1.1.1.1:80"), new("1.1.1.1:80")];
    let added = routes.import(listed, Vec::new(), None).await.unwrap();
    let mut names = Vec::new();
    for id in added {
        names.push(routes.get(id).await.unwrap().name.to_string());
    }
    assert_eq!(names, ["DE 2", "DE 3", "1.1.1.1:80", "1.1.1.1:80 2"]);
    // The built-in one is called Direct only in the database.
    routes
        .add(vec![new("http://3.3.3.3:80#Direct")], None)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_saved_proxy_is_found_by_everything_but_its_protocol() {
    let setup = setup().await;
    let key = setup.vault.key().await.unwrap();
    let routes = setup.store.routes();
    let saved = ["socks5://a:b@1.1.1.1:80", "http://2.2.2.2:80"].map(new);
    let added = routes.add(saved.into(), Some(key.clone())).await.unwrap();
    let asked = [
        "1.1.1.1:80:a:b",
        "1.1.1.1:80:a:c",
        "1.1.1.1:81:a:b",
        "2.2.2.2:80",
        "a@2.2.2.2:80",
    ];
    let proxies = asked.map(new).map(|route| (route.way, route.password));
    let known = routes.known(proxies.into(), Some(key)).await.unwrap();
    assert_eq!(known.len(), 2);
    assert_eq!((known[&0], known[&3]), (added[0].id, added[1].id));
}

#[tokio::test]
async fn a_chain_holds_its_proxies() {
    let setup = setup().await;
    let routes = setup.store.routes();
    let proxies = [
        "http://1.1.1.1:80",
        "http://2.2.2.2:80",
        "http://3.3.3.3:80",
    ]
    .map(new);
    let ids: Vec<_> = routes
        .add(proxies.into(), None)
        .await
        .unwrap()
        .iter()
        .map(|card| card.id)
        .collect();
    let made = routes
        .add(vec![chain("Two", &[ids[1], ids[0]])], None)
        .await
        .unwrap();
    assert_eq!(
        made[0].way,
        Way::Chain {
            hops: vec![ids[1], ids[0]]
        }
    );
    let hops = routes.full_way(made[0].id, None).await.unwrap();
    assert_eq!(hops.proxies()[0].proxy.address(), "2.2.2.2:80");

    for bad in [
        vec![ids[0]],
        vec![ids[0], ids[0]],
        vec![ids[0], RouteId::DIRECT],
        vec![ids[0], made[0].id],
        ids.iter()
            .copied()
            .chain([RouteId::new(), RouteId::new(), RouteId::new()])
            .collect(),
    ] {
        let refused = routes.add(vec![chain("Bad", &bad)], None).await;
        assert!(matches!(refused, Err(StoreError::BadChain)), "{refused:?}");
    }
    let turned = RouteEdit {
        way: Some(chain("Other", &[ids[1], ids[2]]).way),
        ..RouteEdit::default()
    };
    let refused = routes.update(ids[0], turned, None).await;
    assert!(matches!(refused, Err(StoreError::BadChain)), "{refused:?}");
    let refused = routes.delete(vec![ids[0]], None).await;
    assert!(matches!(
        refused,
        Err(StoreError::RouteInUse {
            profiles: 0,
            chains: 1
        })
    ));
    assert_eq!(
        routes.delete(vec![ids[0], made[0].id], None).await.unwrap(),
        2
    );
    for way in [vec![RouteId::DIRECT], vec![ids[2]]] {
        let refused = routes.delete(way, Some(ids[2])).await;
        assert!(matches!(refused, Err(StoreError::RouteIsBuiltIn)));
    }
}

fn fetched(lines: &[&str]) -> Fetched {
    let servers = lines.iter().map(|line| {
        let NewRoute {
            name,
            way,
            password,
        } = new(line);
        Listed {
            name: name.map(|name| name.to_string()),
            way,
            password,
        }
    });
    Fetched {
        refresh_hours: 6,
        usage: Usage::default(),
        servers: servers.collect(),
        problem: None,
    }
}

async fn subscribe(setup: &Setup, lines: &[&str]) -> SubscriptionId {
    let (name, host) = (RouteName::new("Provider").unwrap(), "sub.example".into());
    let address = Password::new("https://sub.example/a".into());
    let key = setup.vault.key().await.unwrap();
    let subscriptions = setup.store.subscriptions();
    let added = subscriptions.add(name, host, address, fetched(lines), key);
    added.await.unwrap().id
}

#[tokio::test]
async fn whatever_goes_through_a_server_keeps_it() {
    let setup = setup().await;
    let routes = setup.store.routes();
    let lines = [
        "http://1.1.1.1:80#Program",
        "http://2.2.2.2:80#First",
        "http://3.3.3.3:80#Second",
        "http://4.4.4.4:80#Nobody",
    ];
    let provider = subscribe(&setup, &lines).await;
    let cards = routes.list().await.unwrap();
    let id = |name: &str| {
        let card = cards.iter().find(|card| card.name.as_str() == name);
        card.unwrap().id
    };
    let pair = chain("Pair", &[id("First"), id("Second")]);
    routes.add(vec![pair], None).await.unwrap();
    let program = Settings {
        network_app_route: Some(id("Program")),
        ..Settings::default()
    };
    setup.store.settings().put(&program).await.unwrap();

    let refused = routes.delete(vec![id("Program")], Some(id("Nobody"))).await;
    assert!(matches!(refused, Err(StoreError::ProgramGoesThrough)));
    setup.store.subscriptions().delete(provider).await.unwrap();
    let left = routes.list().await.unwrap();
    let mut left: Vec<_> = left.iter().map(|card| card.name.as_str()).collect();
    left.sort_unstable();
    assert_eq!(left, ["Direct", "First", "Pair", "Program", "Second"]);
}

#[tokio::test]
async fn a_refresh_tells_which_servers_have_other_settings() {
    let setup = setup().await;
    let provider = subscribe(&setup, &["http://1.1.1.1:80", "http://2.2.2.2:80"]).await;
    let next = [
        "http://1.1.1.1:80",
        "socks5://2.2.2.2:80",
        "http://3.3.3.3:80",
    ];
    let key = setup.vault.key().await.unwrap();
    let subscriptions = setup.store.subscriptions();
    let changed = subscriptions.refresh(provider, fetched(&next), key).await;
    let changed = changed.unwrap();
    assert_eq!(changed.len(), 1);
    let changed = setup.store.routes().get(changed[0]).await.unwrap();
    assert_eq!(changed.name.as_str(), "2.2.2.2:80");
}

/// The file of a VPN with these name servers. Its keys and its server are always the same.
fn vpn(dns: &str) -> Listed {
    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    let conf = parse_conf(&format!(
        "[Interface]\nPrivateKey = {KEY}\nAddress = 10.0.0.2/32\nDNS = {dns}\n[Peer]\n\
         PublicKey = {KEY}\nEndpoint = vpn.example.com:51820\nAllowedIPs = 0.0.0.0/0\n"
    ));
    let conf = conf.unwrap();
    Listed {
        name: None,
        way: Way::Tunnel(conf.tunnel),
        password: conf.keys,
    }
}

#[tokio::test]
async fn a_file_a_person_has_given_outlives_the_next_answer_of_the_subscription() {
    let setup = setup().await;
    let provider = subscribe(&setup, &[]).await;
    let key = setup.vault.key().await.unwrap();
    let (routes, subscriptions) = (setup.store.routes(), setup.store.subscriptions());
    let answer = || Fetched {
        servers: vec![vpn("10.0.0.1")],
        ..fetched(&[])
    };
    let refresh = async || {
        let renewed = subscriptions.refresh(provider, answer(), key.clone()).await;
        let mut cards = routes.list().await.unwrap();
        cards.retain(|card| !card.is_built_in());
        (renewed.unwrap().len(), cards)
    };
    let (_, first) = refresh().await;
    let theirs = vpn("10.0.0.9");
    let known = vec![(first[0].id, theirs.clone())];
    let done = routes.import(Vec::new(), known, Some(key.clone())).await;
    assert_eq!(done.unwrap(), []);
    let (renewed, now) = refresh().await;
    assert_eq!((renewed, now.len()), (0, 1), "one key is for one way");
    assert_eq!((now[0].id, &now[0].way), (first[0].id, &theirs.way));
    assert_eq!(now[0].subscription, None);
}

#[tokio::test]
async fn an_import_is_done_whole_or_not_at_all() {
    let setup = setup().await;
    let (routes, key) = (setup.store.routes(), Some(setup.vault.key().await.unwrap()));
    let Listed { way, password, .. } = vpn("10.0.0.1");
    let saved = NewRoute {
        name: None,
        way,
        password,
    };
    let id = routes.add(vec![saved], key.clone()).await.unwrap()[0].id;
    let known = vec![(id, vpn("10.0.0.9")), (RouteId::new(), vpn("10.0.0.9"))];
    let refused = routes.import(vec![new("1.1.1.1:80")], known, key).await;
    assert!(matches!(refused, Err(StoreError::RouteNotFound(_))));
    let mut cards = routes.list().await.unwrap();
    cards.retain(|card| !card.is_built_in());
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].way, vpn("10.0.0.1").way);
}

/// Somebody only wants to hear less of it: it is the same proxy with the same past.
#[tokio::test]
async fn a_proxy_whose_new_addresses_are_ignored_stays_what_it_is() {
    let setup = setup().await;
    let provider = subscribe(&setup, &["http://a:b@1.1.1.1:80"]).await;
    let routes = setup.store.routes();
    let find = async || {
        let cards = routes.list().await.unwrap();
        let mut ours = cards.into_iter().filter(|card| card.subscription.is_some());
        ours.next().unwrap()
    };
    let before = find().await;
    assert!(!before.ignores_new_address);
    let report = serde_json::from_value(serde_json::json!({
        "checked_at": 0, "exit": "known", "ip": "198.51.100.20", "latency_ms": 1, "datagrams": "no"
    }));
    routes.note_check(before.id, report.unwrap()).await.unwrap();
    let edit = RouteEdit {
        ignores_new_address: Some(true),
        ..RouteEdit::default()
    };
    assert!(!edit.is_about_the_way());
    let after = routes.update(before.id, edit, None).await.unwrap();
    assert!(after.ignores_new_address && after.last_check.is_some());
    assert_eq!(
        (after.subscription, after.password),
        (Some(provider), PasswordState::Set)
    );

    let key = setup.vault.key().await.unwrap();
    let asked = new("http://a:b@1.1.1.1:80");
    let asked = vec![(asked.way, asked.password)];
    let known = routes.known(asked, Some(key.clone())).await.unwrap();
    assert_eq!(known[&0], before.id);

    // Neither another name nor another answer of the subscription changes that.
    let edit = RouteEdit {
        name: Some(RouteName::new("Mine").unwrap()),
        ..RouteEdit::default()
    };
    let renamed = routes.update(before.id, edit, Some(key.clone())).await;
    assert!(renamed.unwrap().ignores_new_address);
    let next = fetched(&["socks5://a:b@1.1.1.1:80"]);
    let subscriptions = setup.store.subscriptions();
    let changed = subscriptions.refresh(provider, next, key).await.unwrap();
    assert_eq!(changed, [before.id]);
    assert!(find().await.ignores_new_address);
}

/// Such lists are common, and they come again every few hours.
#[tokio::test]
async fn a_list_without_protocols_does_not_take_away_the_known_ones() {
    let setup = setup().await;
    let lines = ["1.1.1.1:80", "2.2.2.2:80"];
    let provider = subscribe(&setup, &lines).await;
    let routes = setup.store.routes();
    let cards = routes.list().await.unwrap();
    let first = cards.iter().find(|card| card.name.as_str() == lines[0]);
    let first = first.unwrap().id;
    routes.note_kind(first, Protocol::Socks5).await.unwrap();
    let refresh = async |lines: &[&str]| {
        let key = setup.vault.key().await.unwrap();
        let subscriptions = setup.store.subscriptions();
        let changed = subscriptions.refresh(provider, fetched(lines), key).await;
        let kind = match routes.get(first).await.unwrap().way {
            Way::Proxy(proxy) => Some(proxy.protocol),
            _ => None,
        };
        (changed.unwrap(), kind)
    };
    assert_eq!(refresh(&lines).await, (Vec::new(), Some(Protocol::Socks5)));
    // What the list does name counts.
    let named = ["http://1.1.1.1:80", lines[1]];
    assert_eq!(refresh(&named).await, (vec![first], Some(Protocol::Http)));
}

#[tokio::test]
async fn a_change_keeps_what_is_not_named() {
    let setup = setup().await;
    let key = setup.vault.key().await.unwrap();
    let routes = setup.store.routes();
    let added = routes
        .add(vec![new("a:b@1.1.1.1:80")], Some(key.clone()))
        .await
        .unwrap();
    let id = added[0].id;
    let Way::Proxy(moved) = new("a@4.4.4.4:80").way else {
        return;
    };
    let edit = RouteEdit {
        way: Some(Way::Proxy(moved)),
        ..RouteEdit::default()
    };
    routes.update(id, edit, Some(key.clone())).await.unwrap();
    let hops = routes.full_way(id, Some(key.clone())).await.unwrap();
    assert_eq!(
        (
            hops.proxies()[0].proxy.address().as_str(),
            hops.proxies()[0].password.expose().as_str()
        ),
        ("4.4.4.4:80", "b")
    );
    // It is found by its new address with the old password.
    let asked = new("a@4.4.4.4:80").way;
    let asked = vec![(asked, Password::new("b".to_owned()))];
    assert_eq!(
        routes.known(asked, Some(key.clone())).await.unwrap()[&0],
        id
    );

    let edit = RouteEdit {
        password: Some(Password::default()),
        ..RouteEdit::default()
    };
    let card = routes.update(id, edit, None).await.unwrap();
    assert_eq!(card.password, PasswordState::None);
    let hops = routes.full_way(id, None).await.unwrap();
    assert_eq!(hops.proxies()[0].password.expose(), "");
    let refused = routes
        .update(RouteId::DIRECT, RouteEdit::default(), None)
        .await;
    assert!(matches!(refused, Err(StoreError::RouteIsBuiltIn)));
}

fn tor(country: &str) -> Way {
    Way::Tor(Tor {
        country: Some(country.to_owned()),
        bridges: Bridges::None,
    })
}

fn tor_problem(result: &Result<impl Sized, StoreError>) -> Option<TorProblem> {
    match result {
        Err(StoreError::Way(WayProblem::Tor(problem))) => Some(*problem),
        _ => None,
    }
}

/// Tor reads its settings line by line.
const TWO_LINES: &str = "DE}\nControlPort 9051\nLog {";

#[tokio::test]
async fn a_way_is_looked_at_whoever_writes_it() {
    let setup = setup().await;
    let routes = setup.store.routes();
    let route = |way| NewRoute {
        name: None,
        way,
        password: Password::default(),
    };
    let refused = routes.add(vec![route(tor(TWO_LINES))], None).await;
    assert_eq!(tor_problem(&refused), Some(TorProblem::Country));
    let added = routes.add(vec![route(tor("DE"))], None).await;
    let id = added.unwrap()[0].id;
    let edit = RouteEdit {
        way: Some(tor(TWO_LINES)),
        ..RouteEdit::default()
    };
    let refused = routes.update(id, edit, None).await;
    assert_eq!(tor_problem(&refused), Some(TorProblem::Country));
    assert_eq!(routes.get(id).await.unwrap().way, tor("DE"));
}

/// Earlier versions took the ways of a file with profiles without a look. They are still listed,
/// so that they can be changed or deleted, but nobody goes there.
#[tokio::test]
async fn an_odd_way_of_the_past_is_seen_and_not_used() {
    let setup = setup().await;
    let routes = setup.store.routes();
    let route = NewRoute {
        name: None,
        way: tor("DE"),
        password: Password::default(),
    };
    let id = routes.add(vec![route], None).await.unwrap()[0].id;
    let good = routes.full_way(id, None).await;
    assert!(matches!(good, Ok(FullWay::Tor(..))));
    let conn = rusqlite::Connection::open(setup.dir.path().join("hiddenpool.db")).unwrap();
    let params = serde_json::json!({ "country": TWO_LINES, "bridges": "none" });
    let odd = "UPDATE route SET params = ?2 WHERE id = ?1";
    conn.execute(odd, [id.to_string(), params.to_string()])
        .unwrap();
    drop(conn);

    assert_eq!(routes.list().await.unwrap().len(), 2);
    let used = routes.full_way(id, None).await;
    assert_eq!(tor_problem(&used), Some(TorProblem::Country));
    let edit = RouteEdit {
        way: Some(tor("NL")),
        ..RouteEdit::default()
    };
    routes.update(id, edit, None).await.unwrap();
    assert!(routes.full_way(id, None).await.is_ok());
}

/// Up to 0.2.2 a report could name its address twice, and no proxy could be read after it.
#[tokio::test]
async fn a_check_nobody_can_read_is_no_check() {
    let setup = setup().await;
    let routes = setup.store.routes();
    let line = vec![new("http://1.1.1.1:80")];
    let id = routes.add(line, None).await.unwrap()[0].id;
    let doubled = r#"{"checked_at":1,"exit":"known","ip":"198.51.100.21",
        "datagrams":"other_address","ip":"198.51.100.21"}"#;
    let conn = rusqlite::Connection::open(setup.dir.path().join("hiddenpool.db")).unwrap();
    let old = "INSERT INTO route_check (route_id, checked_at, report) VALUES (?1, 1, ?2)";
    conn.execute(old, [&id.to_string(), doubled]).unwrap();
    drop(conn);

    assert_eq!(routes.list().await.unwrap().len(), 2);
    assert!(routes.full_way(id, None).await.is_ok());
    assert_eq!(routes.get(id).await.unwrap().last_check, None);
    assert_eq!(routes.checks(id).await.unwrap(), []);
    let report = CheckReport {
        checked_at: 2,
        exit: Exit::Known {
            ip: [198, 51, 100, 20].into(),
        },
        ipv6: None,
        ipv6_country: None,
        latency_ms: None,
        datagrams: DatagramCheck::OtherAddress {
            ip: [198, 51, 100, 21].into(),
        },
        problem: None,
        bare: Bare::No,
        told: Vec::new(),
        place: None,
    };
    routes.note_check(id, report.clone()).await.unwrap();
    assert_eq!(routes.get(id).await.unwrap().last_check, Some(report));
}

#[tokio::test]
async fn a_secret_does_not_go_over_to_another_kind_of_way() {
    const ID: &str = "0c5a4c8e-2f6b-4d3a-9e1f-7a8b9c0d1e2f";
    let setup = setup().await;
    let key = setup.vault.key().await.unwrap();
    let routes = setup.store.routes();
    let link = format!("vless://{ID}@h.example:443?security=tls");
    let Line::Other(server) = parse_line(&link, &Protocol::Unknown) else {
        return assert_eq!(link, "a server");
    };
    let server = NewRoute {
        name: None,
        way: server.way,
        password: server.password,
    };
    let proxy = new("a:b@1.1.1.1:80");
    let added = routes.add(vec![server, proxy], Some(key.clone()));
    let [server, proxy] = &added.await.unwrap()[..] else {
        return assert_eq!(link, "two ways");
    };
    let change = |id, way| {
        let edit = RouteEdit {
            way: Some(way),
            ..RouteEdit::default()
        };
        routes.update(id, edit, Some(key.clone()))
    };
    let card = change(server.id, new("socks5://a@2.2.2.2:80").way)
        .await
        .unwrap();
    assert_eq!(card.password, PasswordState::None);
    let way = routes.full_way(server.id, Some(key.clone())).await.unwrap();
    assert_eq!(way.proxies()[0].password.expose(), "");
    // Bridges are no password either, and the other way round.
    let own = Way::Tor(Tor {
        country: None,
        bridges: Bridges::Own,
    });
    let refused = change(proxy.id, own).await;
    assert_eq!(tor_problem(&refused), Some(TorProblem::NoBridges));
    // The old password has to fit another protocol as well.
    let refused = change(proxy.id, new("socks4://1.1.1.1:80").way).await;
    let problem = WayProblem::Proxy(ProxyProblem::PasswordNotUsed);
    assert!(matches!(refused, Err(StoreError::Way(told)) if told == problem));
}
