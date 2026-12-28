//! Profiles with a password: what is hidden, and that nothing else changes for whoever knows it.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{WRITTEN, create_one, identity, new_key, seal};
use hp_crypto::Key;
use hp_domain::backup::CopyKind;
use hp_domain::command::profiles::{
    ProfileBulkUpdate, ProfilePart, ProfilePatch, ProfileRevert, ProfileUpdate,
};
use hp_domain::identity::{ReplaceReason, SelfCheck};
use hp_domain::profile::{
    GroupName, LabelColor, ProfileCard, ProfileName, RouteName, StageName, Tag, VersionId,
};
use hp_domain::route::{Line, Password, Protocol, parse_line};
use hp_domain::subscription::Usage;
use hp_domain::{ProfileId, SystemClock};
use hp_platform::test_support::MemoryKeychain;
use hp_store::{Fetched, Store, StoreError, Unlocked, Vault, Written, want_back};
use serde_json::json;
use zeroize::Zeroizing;

async fn open(folder: &Path) -> Store {
    Store::open(folder, Arc::new(SystemClock)).await.unwrap()
}

async fn create(store: &Store) -> ProfileCard {
    let new = json!({ "name": "Shop", "count": 1, "engine": "aliasmode",
        "note": "secret-note", "tags": ["secret-tag"], "pinned": true,
        "picture": { "shape": "megaphone", "color": "red" } });
    create_one(store, new, "Secret/Zone").await
}

async fn unlock(store: &Store, id: ProfileId, password: &Arc<Key>) {
    let row = store.seals().get(id).await.unwrap().unwrap();
    let key = row.envelope.open(password).unwrap();
    let key = Unlocked::new(key, Some(Arc::clone(password))).unwrap();
    store.seals().unlock(id, Arc::new(key));
}

fn patch(id: ProfileId, patch: serde_json::Value) -> ProfileUpdate {
    ProfileUpdate {
        profile_id: id,
        patch: serde_json::from_value::<ProfilePatch>(patch).unwrap(),
    }
}

/// The same card without what a password adds.
fn plain(mut card: ProfileCard) -> ProfileCard {
    card.seal = None;
    card.updated_at = 0;
    card
}

/// Whether the file tells what [`create`] has made.
fn tells(file: &Path) -> bool {
    let content = std::fs::read(file).unwrap();
    let words: [&[u8]; 4] = [
        b"Secret/Zone",
        b"secret-note",
        b"secret-tag",
        b"\"megaphone",
    ];
    let is_there = |word: &[u8]| content.windows(word.len()).any(|part| part == word);
    words.into_iter().any(is_there)
}

#[tokio::test]
async fn nothing_but_the_name_is_left_in_the_open() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let id = create(&store).await.id;
    let ignores = patch(id, json!({ "ignores_new_address": true }));
    let card = store.profiles().update(ignores).await.unwrap();
    let password = seal(&store, card.id).await;

    // Whoever knows the password sees the same profile as before.
    let shown = store.profiles().get(card.id).await.unwrap();
    assert!(!shown.is_locked() && shown.seal.unwrap().size == 300);
    assert_eq!(plain(shown), plain(card.clone()));
    let (own, _) = store.identities().get(card.id).await.unwrap();
    assert_eq!(own.geo.unwrap().time_zone, "Secret/Zone");

    store.seals().lock(card.id);
    let shown = store.profiles().list(false).await.unwrap().remove(0);
    assert_eq!((&shown.name, shown.is_locked()), (&card.name, true));
    assert_eq!(shown, shown.concealed());
    assert!(matches!(
        store.identities().get(card.id).await,
        Err(StoreError::Locked(id)) if id == card.id
    ));
    assert_eq!(store.profiles().tags().await.unwrap(), []);

    // Neither do the files of the database tell more.
    store.close().await.unwrap();
    for file in std::fs::read_dir(dir.path()).unwrap().flatten() {
        assert!(!tells(&file.path()), "{:?}", file.path());
    }

    // Another start, the same password.
    let store = open(dir.path()).await;
    assert!(store.profiles().get(card.id).await.unwrap().is_locked());
    unlock(&store, card.id, &password).await;
    let shown = store.profiles().get(card.id).await.unwrap();
    assert_eq!(shown.note, card.note);
}

/// It is read with its key or without, and never fails for losing it on the way.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_that_is_being_locked_does_not_spoil_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let id = create(&store).await.id;
    seal(&store, id).await;
    let key = store.seals().key(id).unwrap();
    let reading = tokio::spawn({
        let store = store.clone();
        async move {
            for _ in 0..500 {
                store.profiles().list(false).await?;
            }
            Ok::<_, StoreError>(())
        }
    });
    while !reading.is_finished() {
        store.seals().lock(id);
        store.seals().unlock(id, Arc::clone(&key));
        tokio::task::yield_now().await;
    }
    reading.await.unwrap().unwrap();
}

async fn until_nothing_tells(files: &[PathBuf]) {
    let since = Instant::now();
    while files.iter().any(|file| tells(file)) {
        let waited = since.elapsed();
        assert!(waited < Duration::from_secs(5), "it is still told");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn an_older_copy_tells_no_more_than_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let (card, other) = (create(&store).await, create(&store).await.id);
    let backups = dir.path().join("backups");
    store.back_up(dir.path(), CopyKind::Daily).await.unwrap();
    store
        .back_up(dir.path(), CopyKind::PreUpdate)
        .await
        .unwrap();
    // Neither a broken one nor one from before there were passwords is in the way of the others.
    std::fs::write(backups.join("daily").join("a-broken.db"), "no database").unwrap();
    let ancient = rusqlite::Connection::open(backups.join("daily").join("b.db")).unwrap();
    let schema = "CREATE TABLE profile AS SELECT ?1 AS id, 0 AS sealed";
    ancient.execute(schema, [other.to_string()]).unwrap();
    let copies = hp_store::copies(dir.path());
    let files: Vec<PathBuf> = copies.iter().map(|copy| backups.join(&copy.name)).collect();
    assert!(files.len() == 2 && files.iter().all(|file| tells(file)));
    let before = std::fs::read(&files[0]).unwrap();
    let password = seal(&store, card.id).await;
    seal(&store, other).await;
    until_nothing_tells(&files).await;

    // A copy the program did not get to, whatever was in the way.
    store.close().await.unwrap();
    std::fs::write(&files[0], before).unwrap();
    let store = open(dir.path()).await;
    until_nothing_tells(&files).await;
    store.close().await.unwrap();

    // It is still good for what it is there for.
    want_back(dir.path(), &copies[0].name).unwrap();
    let store = open(dir.path()).await;
    let shown = store.profiles().get(card.id).await.unwrap();
    assert!(shown.is_locked() && shown.name == card.name);
    unlock(&store, card.id, &password).await;
    let shown = store.profiles().get(card.id).await.unwrap();
    assert_eq!(plain(shown), plain(card));
}

#[tokio::test]
async fn an_unlocked_profile_changes_like_any_other() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let card = create(&store).await;
    let password = seal(&store, card.id).await;
    let (profiles, id) = (store.profiles(), card.id);
    let change = patch(id, json!({ "note": "new", "tags": ["one", "two", "ONE"] }));
    profiles.update(change).await.unwrap();
    let many = json!({ "profile_ids": [id], "add_tags": ["three"], "remove_tags": ["two"] });
    let many: ProfileBulkUpdate = serde_json::from_value(many).unwrap();
    let before = profiles.bulk_update(many).await.unwrap();
    profiles.note_session(id, true).await.unwrap();
    profiles
        .accept_place(id, "\"DE\"".to_owned())
        .await
        .unwrap();
    let to = Some(Tag::new("four").unwrap());
    let renamed = profiles.replace_tag(Tag::new("three").unwrap(), to).await;
    assert_eq!(renamed.unwrap(), 1);
    let identities = store.identities();
    let check = SelfCheck {
        checked_at: 5,
        findings: Vec::new(),
    };
    let (own, _) = identities.get(id).await.unwrap();
    identities.note_check(id, own, check).await.unwrap();
    let old = profiles.get(id).await.unwrap().engine_version;
    let new = VersionId::try_from("160.0".to_owned()).unwrap();
    let engine = card.engine.clone();
    let changed = profiles.change_version(engine, old, new, None).await;
    changed.unwrap();
    assert_eq!(identities.last_check(id).await.unwrap(), None);
    let other = identity("Asia/Tokyo");
    let replaced = identities
        .replace(id, other, ReplaceReason::Regenerate)
        .await;
    replaced.unwrap();

    // All of it is still there after the profile has been locked.
    store.seals().lock(id);
    unlock(&store, id, &password).await;
    let now = profiles.get(id).await.unwrap();
    let tags: Vec<&str> = now.tags.iter().map(Tag::as_str).collect();
    assert_eq!(
        (now.note.as_str(), &tags[..]),
        ("new", &["four", "one"][..])
    );
    assert!(now.last_launch_at.is_some());
    assert_eq!(
        profiles.accepted_place(id).await.unwrap().unwrap(),
        "\"DE\""
    );
    let uses = profiles.tags().await.unwrap();
    assert_eq!(uses.iter().map(|tag| tag.count).collect::<Vec<_>>(), [1, 1]);
    let (own, history) = identities.get(id).await.unwrap();
    assert_eq!(
        (own.geo.unwrap().time_zone, history.len()),
        ("Asia/Tokyo".into(), 1)
    );
    identities.restore(id, history[0].id).await.unwrap();
    let (own, history) = identities.get(id).await.unwrap();
    assert_eq!(
        (own.geo.unwrap().time_zone, history.len()),
        ("Secret/Zone".into(), 1)
    );

    let back = ProfileRevert {
        profiles: before,
        parts: [ProfilePart::Tags].into(),
    };
    profiles.revert(back).await.unwrap();
    let tags = profiles.get(id).await.unwrap().tags;
    assert_eq!(
        tags.iter().map(Tag::as_str).collect::<Vec<_>>(),
        ["one", "two"]
    );
}

/// The table does not tell the stage of such a profile.
#[tokio::test]
async fn an_unlocked_profile_goes_on_when_its_stage_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let (profiles, stages) = (store.profiles(), store.stages());
    let new = async |name| {
        let stage = stages.create(StageName::new(name).unwrap(), LabelColor::Blue);
        stage.await.unwrap().id
    };
    let (old, next) = (new("Old").await, new("Next").await);
    let id = create(&store).await.id;
    seal(&store, id).await;
    let change = json!({ "stage_id": old });
    profiles.update(patch(id, change)).await.unwrap();
    assert_eq!(stages.delete(old, Some(next)).await.unwrap(), 1);
    assert_eq!(profiles.get(id).await.unwrap().stage_id, Some(next));
}

/// Neither does it tell the proxy.
#[tokio::test]
async fn a_server_an_unlocked_profile_goes_through_outlives_its_subscription() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let vault = Vault::new(store.clone(), Arc::new(MemoryKeychain::default()), "0123");
    let servers = ["http://1.1.1.1:80#Used", "http://2.2.2.2:80#Free"].into_iter();
    let servers = servers.filter_map(|line| match parse_line(line, &Protocol::Unknown) {
        Line::Proxy(listed) => Some(listed.into()),
        _ => None,
    });
    let fetched = Fetched {
        refresh_hours: 6,
        usage: Usage::default(),
        servers: servers.collect(),
        problem: None,
    };
    let (name, host) = (RouteName::new("Provider").unwrap(), "sub.example".into());
    let address = Password::new("https://sub.example/a".into());
    let (subscriptions, key) = (store.subscriptions(), vault.key().await.unwrap());
    let provider = subscriptions.add(name, host, address, fetched, key).await;
    let cards = store.routes().list().await.unwrap();
    let used = cards.iter().find(|card| card.name.as_str() == "Used");
    let used = used.unwrap().id;

    let id = create(&store).await.id;
    seal(&store, id).await;
    let change = patch(id, json!({ "route_id": used }));
    store.profiles().update(change).await.unwrap();
    subscriptions.delete(provider.unwrap().id).await.unwrap();
    let left = store.routes().list().await.unwrap();
    let mut left: Vec<_> = left.iter().map(|card| card.name.as_str()).collect();
    left.sort_unstable();
    assert_eq!(left, ["Direct", "Used"]);
}

#[tokio::test]
async fn a_locked_profile_can_be_renamed_and_thrown_away_but_not_changed() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let card = create(&store).await;
    let (profiles, id) = (store.profiles(), card.id);
    let group = store
        .groups()
        .create(GroupName::new("Work").unwrap(), LabelColor::Blue)
        .await;
    let password = seal(&store, id).await;
    assert_eq!(profiles.pins().await.unwrap().len(), 1);
    store.seals().lock(id);
    assert_eq!(profiles.pins().await.unwrap().len(), 0, "nobody sees it");
    let group = group.unwrap().id;
    let change = json!({ "name": "Other", "group_id": group });
    let renamed = profiles.update(patch(id, change)).await.unwrap();
    assert_eq!(
        (renamed.name.as_str(), renamed.group_id),
        ("Other", Some(group))
    );
    for change in [
        json!({ "note": "x" }),
        json!({ "pinned": true }),
        json!({ "tags": ["x"] }),
    ] {
        let refused = profiles.update(patch(id, change)).await;
        assert!(matches!(refused, Err(StoreError::Locked(_))), "{refused:?}");
    }
    let copy = profiles.duplicate(id, identity("x"), |_| {}).await;
    assert!(matches!(copy, Err(StoreError::Locked(_))));
    assert_eq!(profiles.trash(vec![id]).await.unwrap(), 1);
    assert_eq!(profiles.restore(vec![id]).await.unwrap(), 1);

    unlock(&store, id, &password).await;
    let now = profiles.get(id).await.unwrap();
    assert_eq!((now.name.as_str(), &now.note), ("Other", &card.note));
}

#[tokio::test]
async fn a_copy_has_the_same_password_and_another_key() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let card = create(&store).await;
    let password = seal(&store, card.id).await;
    let rename = |card: &mut ProfileCard| card.name = ProfileName::new("Copy").unwrap();
    let copy = store
        .profiles()
        .duplicate(card.id, identity("x"), rename)
        .await;
    let copy = copy.unwrap();
    assert_eq!((copy.note.clone(), copy.is_locked()), (card.note, false));
    store.seals().lock(copy.id);
    assert!(store.profiles().get(copy.id).await.unwrap().is_locked());
    let rows = store.seals().list().await.unwrap();
    assert_ne!(rows[0].envelope.key_id, rows[1].envelope.key_id);
    unlock(&store, copy.id, &password).await;
    let read = store.profiles().get(copy.id).await.unwrap();
    assert_eq!(read.name.as_str(), "Copy");
}

#[tokio::test]
async fn without_a_password_everything_is_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let card = create(&store).await;
    let first = store.identities().get(card.id).await.unwrap().0;
    let identities = store.identities();
    let change = identities.replace(card.id, identity("x"), ReplaceReason::Regenerate);
    change.await.unwrap();
    let before = store.identities().get(card.id).await.unwrap();
    seal(&store, card.id).await;
    store.seals().take_key(card.id).await.unwrap();
    assert!(store.seals().get(card.id).await.unwrap().is_none());
    let now = store.profiles().get(card.id).await.unwrap();
    assert_eq!((now.seal, plain(now.clone())), (None, plain(card.clone())));
    let after = store.identities().get(card.id).await.unwrap();
    assert_eq!(after, before);
    store
        .identities()
        .restore(card.id, after.1[0].id)
        .await
        .unwrap();
    assert_eq!(store.identities().get(card.id).await.unwrap().0, first);
    // Its tags are found again, and it can be locked once more.
    assert_eq!(store.profiles().tags().await.unwrap().len(), 1);
    seal(&store, card.id).await;
}

#[tokio::test]
async fn the_key_of_open_data_is_kept_until_they_are_sealed() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let vault = Vault::new(store.clone(), Arc::new(MemoryKeychain::default()), "0123");
    let vault = vault.key().await.unwrap();
    let id = create(&store).await.id;
    seal(&store, id).await;
    let seals = store.seals();
    let left = || async { seals.left_key(id, Arc::clone(&vault)).await.unwrap() };
    assert!(left().await.is_none());
    seals.opens(id, Some(Arc::clone(&vault))).await.unwrap();
    assert!(seals.get(id).await.unwrap().unwrap().is_open);
    let key = seals.key(id).unwrap();
    let kept = left().await.unwrap();
    assert_eq!((kept.id, kept.expose()), (key.key.id, key.key.expose()));
    let written = Written {
        generation: 2,
        ..WRITTEN
    };
    seals.sealed(id, written).await.unwrap();
    let row = seals.get(id).await.unwrap().unwrap();
    assert_eq!((row.generation, row.is_open), (2, false));
    assert!(left().await.is_none());
}

const FILES: [&str; 2] = ["hiddenpool.db", "hiddenpool.db-wal"];

/// With it and the account of the person the archive opens without its password.
fn key_left_in(folder: &Path) -> Vec<u8> {
    let conn = rusqlite::Connection::open(folder.join(FILES[0])).unwrap();
    let sql = "SELECT left_key FROM profile_seal";
    conn.query_row(sql, [], |row| row.get(0)).unwrap()
}

fn has_key(folder: &Path, key: &[u8]) -> bool {
    let contents = FILES.map(|name| std::fs::read(folder.join(name)).unwrap());
    let is_in = |content: &Vec<u8>| content.windows(key.len()).any(|part| part == key);
    contents.iter().any(is_in)
}

/// Until this one is gone the journal stays as it is.
fn reader(folder: &Path) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(folder.join(FILES[0])).unwrap();
    let read = "BEGIN; SELECT COUNT(*) FROM profile;";
    conn.execute_batch(read).unwrap();
    conn
}

/// It ends when the writer is done with whatever it was told before.
async fn rename(store: &Store, id: ProfileId) {
    let other = patch(id, json!({ "name": "Other" }));
    store.profiles().update(other).await.unwrap();
}

#[tokio::test]
async fn no_file_of_the_database_has_the_key_of_a_profile_that_is_sealed_again() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let vault = Vault::new(store.clone(), Arc::new(MemoryKeychain::default()), "0123");
    let vault = vault.key().await.unwrap();
    let id = create(&store).await.id;
    seal(&store, id).await;
    let seals = store.seals();

    for end in ["sealed", "stays sealed", "has no password any more"] {
        seals.opens(id, Some(Arc::clone(&vault))).await.unwrap();
        let key = key_left_in(dir.path());
        assert!(has_key(dir.path(), &key));
        let ended = match end {
            "sealed" => seals.sealed(id, WRITTEN).await,
            "stays sealed" => seals.stays_sealed(id).await,
            _ => seals.take_key(id).await,
        };
        ended.unwrap();
        rename(&store, id).await;
        assert!(!has_key(dir.path(), &key), "{end}");
    }

    seal(&store, id).await;
    seals.opens(id, Some(vault)).await.unwrap();
    let key = key_left_in(dir.path());
    // The program ends before the journal is empty.
    let _reader = reader(dir.path());
    seals.stays_sealed(id).await.unwrap();
    rename(&store, id).await;
    let next = tempfile::tempdir().unwrap();
    for name in FILES {
        std::fs::copy(dir.path().join(name), next.path().join(name)).unwrap();
    }
    assert!(has_key(next.path(), &key));
    let store = open(next.path()).await;
    rename(&store, id).await;
    assert!(!has_key(next.path(), &key));
}

/// What a page held before its last change is in the journal until that is emptied.
#[tokio::test]
async fn a_journal_somebody_reads_is_emptied_later() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let card = create(&store).await;
    let reader = reader(dir.path());
    seal(&store, card.id).await;
    rename(&store, card.id).await;
    drop(reader);

    let journal = dir.path().join(FILES[1]);
    assert!(journal.metadata().unwrap().len() > 0);
    // Half a minute without writes, twice.
    tokio::time::pause();
    tokio::time::sleep(Duration::from_secs(65)).await;
    let since = Instant::now();
    while journal.metadata().unwrap().len() > 0 {
        assert!(
            since.elapsed() < Duration::from_secs(5),
            "it is still there"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[tokio::test]
async fn a_password_nobody_can_read_does_not_hide_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let (broken, whole) = (create(&store).await.id, create(&store).await.id);
    for id in [broken, whole] {
        seal(&store, id).await;
    }
    let conn = rusqlite::Connection::open(dir.path().join("hiddenpool.db")).unwrap();
    let spoil =
        "UPDATE profile_seal SET envelope = zeroblob(length(envelope)) WHERE profile_id = ?1";
    assert_eq!(conn.execute(spoil, [broken.to_string()]).unwrap(), 1);

    let rows = store.seals().list().await.unwrap();
    let ids: Vec<_> = rows.iter().map(|row| row.profile_id).collect();
    assert_eq!(ids, [whole]);
    // It has a password all the same.
    assert!(store.seals().get(broken).await.is_err());
}

/// Whoever has made a file knows the ids of the profiles somebody has once sent to them.
#[tokio::test]
async fn a_profile_cannot_pass_for_another_one_from_inside() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path()).await;
    let (own, foreign) = (create(&store).await, create(&store).await);
    let (envelope, key, _) = new_key();
    let mut settings: serde_json::Value =
        serde_json::from_slice(&store.seals().settings(foreign.id).await.unwrap()).unwrap();
    settings["card"]["id"] = json!(own.id);
    let settings = Zeroizing::new(settings.to_string().into_bytes());
    let seals = store.seals();
    seals.learn(foreign.id, envelope, WRITTEN, 1).await.unwrap();
    let completed = seals.complete(foreign.id, Arc::clone(&key), Some(settings));
    completed.await.unwrap();
    seals.unlock(foreign.id, key);
    let shown = store.profiles().get(foreign.id).await.unwrap();
    assert_eq!((shown.id, shown.is_locked()), (foreign.id, false));
    let mut ids: Vec<_> = store.profiles().list(false).await.unwrap();
    ids.retain(|card| card.id == own.id);
    assert_eq!(ids.len(), 1);
}
