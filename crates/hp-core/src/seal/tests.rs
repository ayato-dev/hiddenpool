//! Archives and keys without any browser.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use hp_domain::SystemClock;
use hp_domain::identity::{Computer, DeviceKind, IdentitySeed, Os, OsFamily};
use hp_platform::test_support::MemoryKeychain;
use serde_json::json;
use tempfile::TempDir;

use super::*;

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
    let made = rows
        .create(new, "159.0".to_owned().try_into().unwrap(), vec![identity])
        .await;
    let id = made.unwrap()[0].id;
    let folder = seals.inner.folders.path(id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("cookies"), "cookies").unwrap();
    id
}

async fn lockable(seals: &SealService) -> Lockable {
    let password = Zeroizing::new("seven quiet lamps under water".to_owned());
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
