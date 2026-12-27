//! Archives and keys without any browser.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use hp_domain::SystemClock;
use hp_domain::backup::CopyKind;
use hp_domain::identity::{Computer, DeviceKind, IdentitySeed, Os, OsFamily};
use hp_platform::test_support::MemoryKeychain;
use serde_json::json;
use tempfile::TempDir;

use super::*;

const PASSWORD: &str = "seven quiet lamps under water";

/// The files of the program on one computer.
struct Desk {
    dir: TempDir,
    keychain: Arc<MemoryKeychain>,
}

fn measure() -> Result<Effort, CryptoError> {
    Ok(Effort {
        memory_kib: 64,
        passes: 1,
        lanes: 1,
        ..Effort::new(1)?
    })
}

fn nobody() -> Hears {
    Arc::new(|_, _| true)
}

impl Desk {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            keychain: Arc::default(),
        }
    }

    async fn start(&self) -> SealService {
        let store = Store::open(self.dir.path(), Arc::new(SystemClock));
        let store = store.await.unwrap();
        SealService::new(SealParts {
            vault: Vault::new(store.clone(), self.keychain.clone(), "test"),
            store,
            folders: ProfileFolders::new(self.dir.path().join("profiles")),
            clock: Arc::new(SystemClock),
            running: Vec::new(),
            measure,
        })
    }
}

/// The numbers of the archives.
fn archives(seals: &SealService, id: ProfileId) -> Vec<u64> {
    let key = seals.inner.store.seals().key(id).unwrap();
    files::own(&seals.inner.folders, id, key.key.id)
}

async fn unlock(seals: &SealService, id: ProfileId) {
    let password = Zeroizing::new(PASSWORD.to_owned());
    assert_eq!(seals.unlock(&[id], password).await.unwrap(), [id]);
}

/// A new profile with something to protect.
async fn profile(seals: &SealService) -> ProfileId {
    let engine = EngineId::ALIASMODE;
    let computer = Computer {
        os: Os {
            family: OsFamily::Windows,
            version: "11".to_owned(),
        },
        cores: 8,
        memory_gb: None,
        monitor: None,
        fonts: <_>::default(),
        language: None,
        time_zone: None,
    };
    let seed = IdentitySeed::random();
    let identity = hp_fingerprint::generate(&engine, DeviceKind::This, &computer, seed, 0);
    let new = json!({ "name": "Shop", "count": 1, "engine": engine });
    let new = serde_json::from_value(new).unwrap();
    let rows = seals.inner.store.profiles();
    let made = rows.create(new, "159.0".to_owned(), vec![identity]).await;
    let id = made.unwrap()[0].id;
    let folder = seals.inner.folders.path(id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("cookies"), "cookies").unwrap();
    id
}

async fn lockable(seals: &SealService) -> Lockable {
    let password = Zeroizing::new(PASSWORD.to_owned());
    seals.prepare(password).await.unwrap()
}

#[tokio::test]
async fn a_second_password_does_not_empty_the_archive() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    for _ in 0..2 {
        seals.give(id, &lock, nobody()).await.unwrap();
        assert!(!seals.inner.folders.path(id).exists());
    }
    seals.open(id, nobody()).await.unwrap();
    let cookies = std::fs::read(seals.inner.folders.path(id).join("cookies"));
    assert_eq!(cookies.unwrap(), b"cookies");
}

#[tokio::test]
async fn one_bad_row_does_not_keep_the_others_open() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (one, other) = (profile(&seals).await, profile(&seals).await);
    let lock = lockable(&seals).await;
    for id in [one, other] {
        seals.give(id, &lock, nobody()).await.unwrap();
        seals.open(id, nobody()).await.unwrap();
        seals.touched(id);
    }
    // The key of the secrets was another one when this was written.
    let spoil = format!("UPDATE profile_seal SET left_version = 99 WHERE profile_id = '{one}'");
    let store = seals.inner.store.clone();
    store.write_raw_for_test(spoil.leak()).await.unwrap();
    store.close().await.unwrap();

    let seals = desk.start().await;
    assert_eq!(seals.left_open().await, [other]);
    assert!(seals.close(other, nobody()).await.unwrap());
    let folders = &seals.inner.folders;
    assert!(folders.path(one).exists() && !folders.path(other).exists());
}

/// The copy does not know that the browser was open when the database broke.
#[tokio::test]
async fn a_copy_of_the_database_does_not_cost_what_lies_open() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.give(id, &lock, nobody()).await.unwrap();
    let store = seals.inner.store.clone();
    store
        .back_up(desk.dir.path(), CopyKind::Daily)
        .await
        .unwrap();
    seals.open(id, nobody()).await.unwrap();
    seals.touched(id);
    let cookies = seals.inner.folders.path(id).join("cookies");
    std::fs::write(&cookies, "new cookies").unwrap();
    store.close().await.unwrap();

    let copies = hp_store::copies(desk.dir.path());
    hp_store::want_back(desk.dir.path(), &copies[0].name).unwrap();
    let seals = desk.start().await;
    // Nobody knows its key here.
    assert_eq!(seals.left_open().await, [] as [ProfileId; 0]);
    assert_eq!(std::fs::read(&cookies).unwrap(), b"new cookies");
    unlock(&seals, id).await;
    assert!(seals.close(id, nobody()).await.unwrap());
    assert!(!cookies.exists());
    seals.open(id, nobody()).await.unwrap();
    assert_eq!(std::fs::read(&cookies).unwrap(), b"new cookies");
}

/// Nobody knows how much of the open data the end of the last run has left.
#[tokio::test]
async fn after_a_crash_the_archive_before_stays_until_the_next_one_was_opened() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.give(id, &lock, nobody()).await.unwrap();
    seals.open(id, nobody()).await.unwrap();
    seals.touched(id);
    seals.inner.store.clone().close().await.unwrap();

    let seals = desk.start().await;
    assert_eq!(seals.left_open().await, [id]);
    assert!(seals.close(id, nobody()).await.unwrap());
    assert_eq!(archives(&seals, id), [2, 1]);
    seals.inner.store.clone().close().await.unwrap();

    let seals = desk.start().await;
    assert_eq!(seals.left_open().await, [] as [ProfileId; 0]);
    unlock(&seals, id).await;
    assert_eq!(archives(&seals, id), [2, 1]);
    seals.open(id, nobody()).await.unwrap();
    seals.touched(id);
    assert!(seals.close(id, nobody()).await.unwrap());
    assert_eq!(archives(&seals, id), [3]);
}
