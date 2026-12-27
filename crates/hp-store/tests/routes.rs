//! Saved proxies and their passwords.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use std::sync::Arc;

use hp_domain::backup::CopyKind;
use hp_domain::profile::RouteName;
use hp_domain::route::{Line, Listed, Password, PasswordState, Protocol, Way, parse_line};
use hp_domain::settings::Settings;
use hp_domain::subscription::Usage;
use hp_domain::{RouteId, SubscriptionId, SystemClock};
use hp_platform::keychain::Keychain;
use hp_platform::test_support::MemoryKeychain;
use hp_store::{Fetched, NewRoute, RouteEdit, Store, StoreError, Vault, copies, want_back};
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
        .add(lines.map(new).into(), Some(key.clone()), true)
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
    let added = store.routes().add(line, Some(key), true).await.unwrap();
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
    assert!(
        vault.is_readable().await.unwrap(),
        "there are no secrets yet"
    );
    let key = vault.key().await.unwrap();
    let added = store
        .routes()
        .add(vec![new("a:b@1.1.1.1:80")], Some(key), true)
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
    assert!(!vault.is_readable().await.unwrap());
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

#[tokio::test]
async fn names_are_unique_and_numbered_only_in_lists() {
    let setup = setup().await;
    let routes = setup.store.routes();
    let line = || new("http://1.1.1.1:80#DE");
    routes.add(vec![line()], None, true).await.unwrap();
    let refused = routes
        .add(vec![new("http://2.2.2.2:80#de")], None, true)
        .await;
    assert!(matches!(refused, Err(StoreError::NameTaken(_))));
    let listed = vec![line(), line(), new("1.1.1.1:80"), new("1.1.1.1:80")];
    let added = routes.add(listed, None, false).await.unwrap();
    let names: Vec<_> = added.iter().map(|card| card.name.as_str()).collect();
    assert_eq!(names, ["DE 2", "DE 3", "1.1.1.1:80", "1.1.1.1:80 2"]);
    // The built-in one is called Direct only in the database.
    routes
        .add(vec![new("http://3.3.3.3:80#Direct")], None, true)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_saved_proxy_is_found_by_everything_but_its_protocol() {
    let setup = setup().await;
    let key = setup.vault.key().await.unwrap();
    let routes = setup.store.routes();
    let saved = ["socks5://a:b@1.1.1.1:80", "http://2.2.2.2:80"].map(new);
    let added = routes
        .add(saved.into(), Some(key.clone()), true)
        .await
        .unwrap();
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
        .add(proxies.into(), None, true)
        .await
        .unwrap()
        .iter()
        .map(|card| card.id)
        .collect();
    let made = routes
        .add(vec![chain("Two", &[ids[1], ids[0]])], None, true)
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
        let refused = routes.add(vec![chain("Bad", &bad)], None, true).await;
        assert!(matches!(refused, Err(StoreError::BadChain)), "{refused:?}");
    }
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
    routes.add(vec![pair], None, true).await.unwrap();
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
        .add(vec![new("a:b@1.1.1.1:80")], Some(key.clone()), true)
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
