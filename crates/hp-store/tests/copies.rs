//! Copies of the database: what they tell, and what happens when one of them comes back.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a broken helper must fail its test"
)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use common::{create_one, identity, seal};
use hp_domain::agent::{JournalEntry, Rights};
use hp_domain::backup::CopyKind;
use hp_domain::identity::ReplaceReason;
use hp_domain::profile::{AgentName, ProfileCard, RouteName};
use hp_domain::route::{Line, Password, Protocol, Way, parse_line};
use hp_domain::settings::Settings;
use hp_domain::{AgentId, Clock, ProfileId};
use hp_platform::test_support::MemoryKeychain;
use hp_store::{KeyMark, NewRoute, Store, Vault, copies, latest_whole, want_back};
use rusqlite::Connection;
use serde_json::json;
use tempfile::TempDir;

const DAY: i64 = 24 * 60 * 60 * 1000;
const NOW: i64 = 1_797_897_600_000;

#[derive(Default)]
struct Watch(AtomicI64);

impl Clock for Watch {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// A computer whose clock can be set.
struct Desk {
    dir: TempDir,
    watch: Arc<Watch>,
}

impl Desk {
    fn new() -> Self {
        let desk = Self {
            dir: tempfile::tempdir().unwrap(),
            watch: Arc::default(),
        };
        desk.it_is(NOW);
        desk
    }

    fn it_is(&self, moment: i64) {
        self.watch.0.store(moment, Ordering::Relaxed);
    }

    async fn start(&self) -> Store {
        let clock = Arc::clone(&self.watch);
        Store::open(self.dir.path(), clock).await.unwrap()
    }

    async fn copy(&self, store: &Store, kind: CopyKind) {
        store.back_up(self.dir.path(), kind).await.unwrap();
    }

    /// Puts the copy of this kind in the place of the database.
    async fn go_back(&self, store: Store, kind: CopyKind) -> Store {
        store.close().await.unwrap();
        let copies = copies(self.dir.path());
        let copy = copies.iter().find(|copy| copy.kind == kind).unwrap();
        want_back(self.dir.path(), &copy.name).unwrap();
        self.start().await
    }

    fn files(&self) -> Vec<PathBuf> {
        let folder = self.dir.path().join("backups");
        let copies = copies(self.dir.path()).into_iter();
        copies.map(|copy| folder.join(copy.name)).collect()
    }
}

async fn create(store: &Store, name: &str) -> ProfileCard {
    let new = json!({ "name": name, "count": 1, "engine": "aliasmode", "note": "of now" });
    create_one(store, new, "Europe/Berlin").await
}

async fn names(store: &Store) -> Vec<String> {
    let cards = store.profiles().list(false).await.unwrap();
    let mut names: Vec<_> = cards.iter().map(|card| card.name.to_string()).collect();
    names.sort();
    names
}

fn count(file: &Path, what: &str) -> i64 {
    let sql = format!("SELECT COUNT(*) FROM {what}");
    let conn = Connection::open(file).unwrap();
    conn.query_row(&sql, [], |row| row.get(0)).unwrap()
}

/// The work with the copies goes on in the background.
async fn until(wanted: impl Fn() -> bool) {
    let since = Instant::now();
    while !wanted() {
        assert!(since.elapsed() < Duration::from_secs(5), "it does not come");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn key(byte: u8) -> KeyMark {
    KeyMark {
        hash: [byte; 32],
        hint: "abcd".to_owned(),
    }
}

async fn agent(store: &Store, name: &str, byte: u8) -> AgentId {
    let (agents, name) = (store.agents(), AgentName::new(name).unwrap());
    let agent = agents.create(name, Rights::default(), key(byte)).await;
    agent.unwrap().id
}

async fn agent_was_here(store: &Store, id: ProfileId) {
    let agents = store.agents();
    let agent = agent(store, "Helper", 1).await;
    let entry = JournalEntry {
        id: 0,
        at: NOW,
        agent_id: Some(agent),
        agent: "Helper".to_owned(),
        command: "page_click".to_owned(),
        profile_ids: vec![id],
        site: Some("https://shop.example".to_owned()),
        params: "{}".to_owned(),
        consent: None,
        error: None,
        took_ms: 1,
    };
    agents.note(entry).await.unwrap();
}

/// The person may have taken it out of the bin since then, and its data are those of now.
#[tokio::test]
async fn whatever_a_copy_has_in_the_bin_has_its_whole_time_again() {
    let desk = Desk::new();
    let store = desk.start().await;
    let id = create(&store, "Shop").await.id;
    store.profiles().trash(vec![id]).await.unwrap();
    desk.it_is(NOW + 27 * DAY);
    desk.copy(&store, CopyKind::Daily).await;
    store.profiles().restore(vec![id]).await.unwrap();
    desk.it_is(NOW + 32 * DAY);
    let store = desk.go_back(store, CopyKind::Daily).await;
    let expired = store.profiles().in_trash_since(NOW + 2 * DAY).await;
    assert_eq!(expired.unwrap(), []);
    let card = store.profiles().get(id).await.unwrap();
    assert_eq!(card.deleted_at, Some(NOW + 32 * DAY));
}

#[tokio::test]
async fn a_password_that_was_taken_away_does_not_come_back_with_a_copy() {
    let desk = Desk::new();
    let store = desk.start().await;
    let card = create(&store, "Shop").await;
    let other = create(&store, "Other").await.id;
    for id in [card.id, other] {
        seal(&store, id).await;
    }
    desk.copy(&store, CopyKind::Daily).await;
    store.seals().take_key(card.id).await.unwrap();
    let (own, _) = store.identities().get(card.id).await.unwrap();

    let store = desk.go_back(store, CopyKind::Daily).await;
    let now = store.profiles().get(card.id).await.unwrap();
    assert_eq!((now.seal, &now.note), (None, &card.note));
    assert_eq!(store.identities().get(card.id).await.unwrap().0, own);
    assert!(store.profiles().get(other).await.unwrap().is_locked());
}

/// The person has disconnected one because its key got out.
#[tokio::test]
async fn agents_may_do_after_a_copy_what_they_might_before() {
    let desk = Desk::new();
    let store = desk.start().await;
    let known = create(&store, "Shop").await.id;
    let gone = agent(&store, "Gone", 1).await;
    let renewed = agent(&store, "Renewed", 2).await;
    let is_open = |mcp_enabled| Settings {
        mcp_enabled,
        ..Settings::default()
    };
    store.settings().put(&is_open(true)).await.unwrap();
    desk.copy(&store, CopyKind::Daily).await;

    let agents = store.agents();
    agents.delete(gone).await.unwrap();
    agents.renew(renewed, key(3)).await.unwrap();
    let new = agent(&store, "New", 4).await;
    let unknown = create(&store, "Later").await.id;
    let both = Some(vec![known, unknown]);
    let allow = agents.allow(new, "page_click".to_owned(), both);
    allow.await.unwrap();
    store.settings().put(&is_open(false)).await.unwrap();

    let store = desk.go_back(store, CopyKind::Daily).await;
    let agents = store.agents();
    let mut found = Vec::new();
    for byte in 1..=4 {
        let agent = agents.with_key([byte; 32]).await.unwrap();
        found.push(agent.map(|agent| agent.id));
    }
    assert_eq!(found, [None, None, Some(renewed), Some(new)]);
    let allowed = agents.get(new).await.unwrap().allowed;
    let allowed: Vec<_> = allowed.iter().map(|one| one.profile_id).collect();
    assert_eq!(allowed, [Some(known)]);
    assert!(!store.settings().get().await.unwrap().mcp_enabled);
}

/// The copy knows neither of these proxies, nor the password of one of them.
#[tokio::test]
async fn a_profile_without_its_password_brings_its_proxies_into_the_copy() {
    let desk = Desk::new();
    let store = desk.start().await;
    let id = create(&store, "Shop").await.id;
    seal(&store, id).await;
    desk.copy(&store, CopyKind::Daily).await;
    store.seals().take_key(id).await.unwrap();
    let keychain = Arc::new(MemoryKeychain::default());
    let key = async |store: &Store| {
        let vault = Vault::new(store.clone(), keychain.clone(), "0123456789abcdef");
        vault.key().await.unwrap()
    };
    let own = key(&store).await;
    let add = async |name: &str, way, password: &str| {
        let new = NewRoute {
            name: Some(RouteName::new(name).unwrap()),
            way,
            password: Password::new(password.to_owned()),
        };
        let routes = store.routes();
        let added = routes.add(vec![new], Some(own.clone())).await;
        added.unwrap()[0].id
    };
    let proxy = |line| match parse_line(line, &Protocol::Unknown) {
        Line::Proxy(listed) => Way::Proxy(listed.proxy),
        other => panic!("{other:?}"),
    };
    let first = proxy("socks5://alice@198.51.100.7:1080");
    let first = add("First", first, "s3cret").await;
    let second = add("Second", proxy("socks5://198.51.100.8:1080"), "").await;
    let hops = vec![first, second];
    let both = add("Both", Way::Chain { hops }, "").await;
    let rows = store.profiles();
    rows.assign_routes(vec![id], vec![both]).await.unwrap();

    let store = desk.go_back(store, CopyKind::Daily).await;
    let card = store.profiles().get(id).await.unwrap();
    assert_eq!((card.seal, card.route_id), (None, both));
    let key = key(&store).await;
    let way = store.routes().full_way(both, Some(key)).await.unwrap();
    let hops = way.proxies();
    let passwords = hops.iter().map(|hop| hop.password.expose().as_str());
    assert_eq!(passwords.collect::<Vec<_>>(), ["s3cret", ""]);
}

#[tokio::test]
async fn a_profile_deleted_for_good_is_in_no_copy() {
    let desk = Desk::new();
    let store = desk.start().await;
    let gone = create(&store, "Gone").await.id;
    create(&store, "Old").await;
    desk.copy(&store, CopyKind::Daily).await;
    desk.copy(&store, CopyKind::PreUpdate).await;
    create(&store, "New").await;
    store.profiles().trash(vec![gone]).await.unwrap();
    assert_eq!(store.profiles().delete(vec![gone]).await.unwrap(), [gone]);
    let files = desk.files();
    let is_in = |file: &PathBuf| count(file, &format!("profile WHERE id = '{gone}'")) > 0;
    until(|| !files.iter().any(is_in)).await;
    assert_eq!(
        files.iter().map(|file| count(file, "profile")).max(),
        Some(1)
    );
    // Nobody needs to know of it any more.
    let left = async || {
        let left = "SELECT COUNT(*) FROM deleted_profile";
        store.count_for_test(left).await.unwrap()
    };
    while left().await > 0 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // Whoever goes back can go forth again: the others are as they were.
    let store = desk.go_back(store, CopyKind::Daily).await;
    assert_eq!(names(&store).await, ["Old"]);
    let store = desk.go_back(store, CopyKind::PreRestore).await;
    assert_eq!(names(&store).await, ["New", "Old"]);
}

/// Something has held the copies from the moment it was deleted until it came back in a file.
#[tokio::test]
async fn a_profile_that_has_come_back_is_not_taken_for_a_deleted_one() {
    let desk = Desk::new();
    let store = desk.start().await;
    let id = create(&store, "Shop").await.id;
    desk.copy(&store, CopyKind::Daily).await;
    let copy = desk.files().remove(0);
    let of_then = std::fs::read(&copy).unwrap();
    std::fs::create_dir(copy.with_file_name("held.db")).unwrap();
    let transfer = store.transfer();
    let luggage = transfer.pack(vec![id], None).await.unwrap();
    store.profiles().trash(vec![id]).await.unwrap();
    store.profiles().delete(vec![id]).await.unwrap();
    let own = (Vec::new(), None);
    let back = transfer.unpack(luggage, Vec::new(), None, own).await;
    assert_eq!(back.unwrap(), [id]);
    store.close().await.unwrap();
    std::fs::write(copy, of_then).unwrap();
    want_back(desk.dir.path(), &copies(desk.dir.path())[0].name).unwrap();
    assert_eq!(names(&desk.start().await).await, ["Shop"]);
}

/// The copies of earlier versions have both.
#[tokio::test]
async fn no_copy_tells_where_agents_were_and_what_a_disposable_profile_has_been() {
    let desk = Desk::new();
    let store = desk.start().await;
    let id = create(&store, "Shop").await.id;
    agent_was_here(&store, id).await;
    let identities = store.identities();
    let other = identity("Asia/Tokyo");
    let replaced = identities.replace(id, other, ReplaceReason::Regenerate);
    replaced.await.unwrap();
    desk.copy(&store, CopyKind::Daily).await;
    let [file] = &desk.files()[..] else {
        panic!("not one copy")
    };
    let told = || {
        [
            count(file, "agent_journal"),
            count(file, "identity_history"),
        ]
    };
    assert_eq!(told(), [0, 1]);

    store.close().await.unwrap();
    let conn = Connection::open(file).unwrap();
    conn.execute_batch(
        "UPDATE profile SET kind = 'disposable';
         INSERT INTO agent_journal (at, agent, command, profiles, params, took_ms)
         VALUES (0, 'a', 'b', '[]', '{}', 0);",
    )
    .unwrap();
    drop(conn);
    let store = desk.start().await;
    until(|| told() == [0, 0]).await;

    // In the database the journal goes on, whatever comes back.
    let store = desk.go_back(store, CopyKind::Daily).await;
    let journal = store.agents().journal(None, None, 10).await.unwrap();
    let site = journal[0].site.as_deref();
    assert_eq!((journal.len(), site), (1, Some("https://shop.example")));
}

/// The battery of the clock is empty, or somebody has set it wrong for a while.
#[tokio::test]
async fn a_copy_that_was_just_made_stays_whatever_the_clock_says() {
    let desk = Desk::new();
    let store = desk.start().await;
    for day in 1..=2 {
        desk.it_is(NOW + day * DAY);
        desk.copy(&store, CopyKind::PreUpdate).await;
    }
    for wrong in [NOW - DAY, NOW] {
        desk.it_is(wrong);
        desk.copy(&store, CopyKind::PreUpdate).await;
        let made: Vec<_> = copies(desk.dir.path())
            .iter()
            .map(|copy| copy.created_at)
            .collect();
        assert!(made.len() == 2 && made.contains(&wrong), "{made:?}");
    }
}

#[tokio::test]
async fn a_copy_that_cannot_come_back_changes_nothing_and_is_told() {
    let desk = Desk::new();
    let store = desk.start().await;
    create(&store, "Old").await;
    desk.copy(&store, CopyKind::Daily).await;
    create(&store, "New").await;
    // Something is where the database of now would go.
    std::fs::write(desk.dir.path().join("backups/pre-restore"), "").unwrap();
    let store = desk.go_back(store, CopyKind::Daily).await;
    assert!(store.is_as_before());
    assert_eq!(names(&store).await, ["New", "Old"]);
    assert!(!desk.dir.path().join("hiddenpool.db.new").exists());
    store.close().await.unwrap();
    assert!(!desk.start().await.is_as_before(), "it is told once");
}

/// Whoever cannot start the program cannot choose another one either.
#[tokio::test]
async fn the_latest_copy_that_can_come_back_is_offered() {
    let desk = Desk::new();
    let store = desk.start().await;
    for day in 0..4 {
        desk.it_is(NOW + day * DAY);
        desk.copy(&store, CopyKind::Daily).await;
    }
    store.close().await.unwrap();
    let [empty, broken, newer, whole] = &desk.files()[..] else {
        panic!("not four copies")
    };
    std::fs::write(empty, "").unwrap();
    std::fs::write(broken, "no database at all").unwrap();
    let conn = Connection::open(newer).unwrap();
    conn.pragma_update(None, "user_version", 9999).unwrap();
    drop(conn);
    let offered = || latest_whole(desk.dir.path()).map(|copy| copy.created_at);
    assert_eq!(offered(), Some(NOW));
    std::fs::write(whole, "").unwrap();
    assert_eq!(offered(), None);
}

#[tokio::test]
async fn the_copies_name_the_files_of_extensions_they_need() {
    let desk = Desk::new();
    let store = desk.start().await;
    let insert = "INSERT INTO extension VALUES (printf('%036d', 1), 'firefox', 'a@b', \
         '00000000-0000-0000-0000-00000000000a', \
         '{\"folder\":\"00000000-0000-0000-0000-00000000000b\"}', '{}', 0)";
    store.write_raw_for_test(insert).await.unwrap();
    desk.copy(&store, CopyKind::Daily).await;
    let update = "UPDATE extension SET waiting = NULL, \
         folder = '00000000-0000-0000-0000-00000000000c'";
    store.write_raw_for_test(update).await.unwrap();
    let folders = store.extensions().folders().await.unwrap();
    let mut folders: Vec<_> = folders.iter().map(ToString::to_string).collect();
    folders.sort();
    let wanted = ["a", "b", "c"].map(|last| format!("00000000-0000-0000-0000-00000000000{last}"));
    assert_eq!(folders, wanted);
}
