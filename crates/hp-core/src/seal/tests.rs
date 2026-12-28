//! Archives and keys without any browser.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use hp_domain::SystemClock;
use hp_domain::backup::CopyKind;
use hp_domain::identity::{Computer, DeviceKind, Identity, IdentitySeed, Os, OsFamily};
use hp_domain::profile::EngineId;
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
    assert_eq!(seals.unlock(&[id], password).await.unwrap().open, [id]);
}

fn identity() -> Identity {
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
    hp_fingerprint::generate(&engine, DeviceKind::This, &computer, seed, 0)
}

/// A new profile with something to protect.
async fn profile(seals: &SealService) -> ProfileId {
    let new = json!({ "name": "Shop", "count": 1, "engine": EngineId::ALIASMODE });
    let new = serde_json::from_value(new).unwrap();
    let rows = seals.inner.store.profiles();
    let version = "159.0".to_owned().try_into().unwrap();
    let made = rows.create(new, version, vec![identity()]).await;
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

/// Puts the only copy there is in the place of the database.
async fn go_back(desk: &Desk, seals: SealService) -> SealService {
    seals.inner.store.clone().close().await.unwrap();
    let copies = hp_store::copies(desk.dir.path());
    let first = copies.last().unwrap();
    hp_store::want_back(desk.dir.path(), &first.name).unwrap();
    desk.start().await
}

/// The copies of an earlier version, and one that something has held, do not know of a password.
#[tokio::test]
async fn a_copy_from_before_the_password_learns_of_it_from_the_archive() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    let before = seals.inner.store.profiles().get(id).await.unwrap();
    let store = seals.inner.store.clone();
    store
        .back_up(desk.dir.path(), CopyKind::Daily)
        .await
        .unwrap();
    let copy = hp_store::copies(desk.dir.path()).remove(0).name;
    let copy = desk.dir.path().join("backups").join(copy);
    let of_then = std::fs::read(&copy).unwrap();
    seals.give(id, &lock, nobody()).await.unwrap();
    store.close().await.unwrap();
    std::fs::write(&copy, of_then).unwrap();

    let seals = go_back(&desk, seals).await;
    seals.left_open().await;
    let shown = seals.inner.store.profiles().get(id).await.unwrap();
    assert!(shown.is_locked());
    assert_eq!(seals.open(id, nobody()).await, Err(SealProblem::Locked));
    unlock(&seals, id).await;
    let shown = seals.inner.store.profiles().get(id).await.unwrap();
    assert_eq!(shown.engine_version, before.engine_version);
    seals.open(id, nobody()).await.unwrap();
    let cookies = seals.inner.folders.path(id).join("cookies");
    assert_eq!(std::fs::read(cookies).unwrap(), b"cookies");
}

#[tokio::test]
async fn a_copy_with_the_old_password_takes_the_new_one() {
    const NEW: &str = "eleven loud trains above clouds";
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.give(id, &lock, nobody()).await.unwrap();
    let store = seals.inner.store.clone();
    store
        .back_up(desk.dir.path(), CopyKind::Daily)
        .await
        .unwrap();
    // The archive with the old one was held by somebody and is still there.
    let old = seals.inner.folders.archive(id, 1, files::WHOLE);
    let of_then = std::fs::read(&old).unwrap();
    let lock = seals.prepare(Zeroizing::new(NEW.to_owned())).await.unwrap();
    seals.change(id, &lock, nobody()).await.unwrap();
    std::fs::write(old, of_then).unwrap();

    let seals = go_back(&desk, seals).await;
    let password = |word: &str| Zeroizing::new(word.to_owned());
    let old = seals.unlock(&[id], password(PASSWORD)).await.unwrap();
    assert_eq!(old.open, []);
    let new = seals.unlock(&[id], password(NEW)).await.unwrap();
    assert_eq!(new.open, [id]);
    seals.open(id, nobody()).await.unwrap();
    let cookies = seals.inner.folders.path(id).join("cookies");
    assert_eq!(std::fs::read(cookies).unwrap(), b"cookies");
}

/// An earlier version has opened the profile empty after its database had gone back, and nobody
/// can tell what is in the archive.
#[tokio::test]
async fn a_new_password_does_not_cost_an_archive_nobody_knows_of() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    let folder = seals.inner.folders.archives(id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("7.hpa"), "older data").unwrap();
    seals.give(id, &lock, nobody()).await.unwrap();
    assert_eq!(archives(&seals, id), [1]);
    seals.take(id, nobody()).await.unwrap();
    let left = std::fs::read_dir(&folder).unwrap().map(Result::unwrap);
    let left: Vec<_> = left.map(|file| std::fs::read(file.path())).collect();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].as_ref().unwrap(), b"older data");
}

/// The archive is what the password was given to, whatever the database knows of it.
#[tokio::test]
async fn a_profile_that_has_a_password_after_all_gets_no_other() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.give(id, &lock, nobody()).await.unwrap();
    let path = seals.inner.folders.archive(id, 1, files::WHOLE);
    let archive = std::fs::read(&path).unwrap();
    seals.take(id, nobody()).await.unwrap();
    // The start has not got to it: something has held it.
    files::drop_open(&seals.inner.folders, id).unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, archive).unwrap();
    let given = seals.give(id, &lock, nobody()).await;
    assert_eq!(given, Err(SealProblem::Locked));
    unlock(&seals, id).await;
    seals.open(id, nobody()).await.unwrap();
    let cookies = seals.inner.folders.path(id).join("cookies");
    assert_eq!(std::fs::read(cookies).unwrap(), b"cookies");
}

#[tokio::test]
async fn the_right_password_is_not_called_wrong() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.give(id, &lock, nobody()).await.unwrap();
    seals.lock(id, false);
    // Its settings are only in the archive, and that is damaged.
    let store = &seals.inner.store;
    let forget = "UPDATE profile_seal SET hidden = x''";
    store.write_raw_for_test(forget).await.unwrap();
    let path = seals.inner.folders.archive(id, 1, files::WHOLE);
    let mut archive = std::fs::read(&path).unwrap();
    let last = archive.len() - 1;
    archive[last] ^= 1;
    std::fs::write(&path, archive).unwrap();
    let password = |word: &str| Zeroizing::new(word.to_owned());
    let right = seals.unlock(&[id], password(PASSWORD)).await.unwrap();
    assert_eq!(right.open, []);
    assert_eq!(right.failed, [(id, SealProblem::Damaged)]);
    let wrong = seals.unlock(&[id], password("another")).await.unwrap();
    assert_eq!((wrong.open, wrong.failed), (vec![], vec![]));
}

/// The next crash finds the key even when this start has not.
#[tokio::test]
async fn data_that_lie_open_already_get_a_key_for_a_crash() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.give(id, &lock, nobody()).await.unwrap();
    seals.open(id, nobody()).await.unwrap();
    seals.touched(id);
    let store = &seals.inner.store;
    let forget = "UPDATE profile_seal SET left_version = NULL, left_nonce = NULL, left_key = NULL";
    store.write_raw_for_test(forget).await.unwrap();
    seals.open(id, nobody()).await.unwrap();
    let left = "SELECT COUNT(*) FROM profile_seal WHERE left_key IS NOT NULL";
    assert_eq!(store.count_for_test(left).await.unwrap(), 1);
}

/// It came with an earlier version of the program, which left them as they were.
#[tokio::test]
async fn data_put_aside_wait_for_the_password_and_get_it() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.inner.folders.spare(id).unwrap();
    // This one has not been there when it got its password.
    let there = seals.inner.folders.forgotten(id).next().unwrap().path(id);
    let elsewhere = desk.dir.path().join("elsewhere");
    std::fs::rename(&there, &elsewhere).unwrap();
    seals.give(id, &lock, nobody()).await.unwrap();
    std::fs::rename(&elsewhere, &there).unwrap();
    seals.inner.store.clone().close().await.unwrap();

    let seals = desk.start().await;
    assert_eq!(seals.left_waiting().await, [id]);
    unlock(&seals, id).await;
    assert!(seals.close(id, nobody()).await.unwrap());
    assert!(!there.exists() && !seals.inner.folders.lies_open(id));
    assert!(!seals.close(id, nobody()).await.unwrap());
    let key = seals.inner.store.seals().key(id).unwrap();
    let there = seals.inner.folders.forgotten(id).next().unwrap();
    files::unpack(&there, id, 1, &key.key, 0, &mut |_, _| true).unwrap();
    let cookies = std::fs::read(there.path(id).join("cookies"));
    assert_eq!(cookies.unwrap(), b"cookies");
}

/// It was held when the opening was given up.
#[tokio::test]
async fn half_an_opening_is_found_and_taken_away() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.give(id, &lock, nobody()).await.unwrap();
    let half = seals.inner.folders.opening(id);
    std::fs::create_dir_all(&half).unwrap();
    std::fs::write(half.join("cookies"), "cookies").unwrap();
    let row = seals.row(id).await.unwrap().unwrap();
    assert!(seals.lies_open(&row));
    assert!(seals.close(id, nobody()).await.unwrap());
    assert!(!half.exists() && !seals.lies_open(&row));
    assert_eq!(archives(&seals, id), [1]);
}

/// The folder was held when it was to go, and nobody can read the archive the database knows of.
#[tokio::test]
async fn open_data_that_are_in_no_archive_are_sealed_and_not_called_so_before() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.give(id, &lock, nobody()).await.unwrap();
    let folder = seals.inner.folders.path(id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("cookies"), "held cookies").unwrap();
    let archive = seals.inner.folders.archive(id, 1, files::WHOLE);
    std::fs::remove_file(archive).unwrap();
    seals.inner.store.clone().close().await.unwrap();

    let seals = desk.start().await;
    assert_eq!(seals.left_waiting().await, [id]);
    let locked = seals.close(id, nobody()).await;
    assert_eq!(locked, Err(SealProblem::Locked));
    unlock(&seals, id).await;
    assert!(seals.close(id, nobody()).await.unwrap());
    assert!(!folder.exists());
    seals.open(id, nobody()).await.unwrap();
    let cookies = std::fs::read(folder.join("cookies"));
    assert_eq!(cookies.unwrap(), b"held cookies");
}

/// A browser nobody follows writes to its old place after its data were sealed.
#[tokio::test]
async fn what_somebody_leaves_beside_the_archive_is_not_taken_for_the_data() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.give(id, &lock, nobody()).await.unwrap();
    let folder = seals.inner.folders.path(id);
    let leave = || {
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Local State"), "{}").unwrap();
    };
    leave();
    seals.change(id, &lock, nobody()).await.unwrap();
    leave();
    seals.open(id, nobody()).await.unwrap();
    let cookies = std::fs::read(folder.join("cookies"));
    assert_eq!(cookies.unwrap(), b"cookies");
    assert!(!folder.join("Local State").exists());
}

/// A document that was opened from the browser keeps it there, and whoever reads it writes on.
#[tokio::test]
async fn what_is_written_into_a_folder_something_keeps_is_sealed_too() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let lock = lockable(&seals).await;
    let (given, changed) = (profile(&seals).await, profile(&seals).await);
    let closed = profile(&seals).await;
    for id in [changed, closed] {
        seals.give(id, &lock, nobody()).await.unwrap();
        seals.open(id, nobody()).await.unwrap();
        seals.touched(id);
    }
    // On its way out a folder goes through this one.
    let way_out = desk.dir.path().join("profiles/.purge");
    std::fs::remove_dir_all(&way_out).unwrap();
    std::fs::write(&way_out, "").unwrap();
    let ended = tokio::join!(
        seals.give(given, &lock, nobody()),
        seals.change(changed, &lock, nobody()),
        seals.close(closed, nobody()),
    );
    assert!(matches!(ended, (Ok(()), Ok(()), Err(_))), "{ended:?}");
    let all = [given, changed, closed];
    let letter = |id| seals.inner.folders.path(id).join("letter.txt");
    for id in all {
        std::fs::write(letter(id), "Dear Alice").unwrap();
    }
    std::fs::remove_file(way_out).unwrap();
    for id in all {
        assert!(seals.close(id, nobody()).await.unwrap());
        assert!(!letter(id).exists());
        seals.open(id, nobody()).await.unwrap();
        assert_eq!(std::fs::read(letter(id)).unwrap(), b"Dear Alice");
    }
}

/// A program with a document from the browser may save it at any moment.
#[tokio::test]
async fn what_is_written_while_the_data_are_sealed_is_not_lost() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.give(id, &lock, nobody()).await.unwrap();
    seals.open(id, nobody()).await.unwrap();
    seals.touched(id);
    let letter = seals.inner.folders.path(id).join("letter.txt");
    let path = letter.clone();
    let saves: Hears = Arc::new(move |done, whole| {
        if done == whole && done > 0 {
            std::fs::write(&path, "Dear Alice").unwrap();
        }
        true
    });
    assert_eq!(seals.close(id, saves).await, Err(SealProblem::Busy));
    assert_eq!(archives(&seals, id), [1]);
    assert!(seals.close(id, nobody()).await.unwrap());
    seals.open(id, nobody()).await.unwrap();
    assert_eq!(std::fs::read(letter).unwrap(), b"Dear Alice");
}

/// Something stands where an archive is on its way out.
#[tokio::test]
async fn a_password_is_not_taken_away_before_its_archives_are() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.give(id, &lock, nobody()).await.unwrap();
    let folder = seals.inner.folders.archives(id);
    std::fs::create_dir_all(folder.join("held").join("x")).unwrap();
    let taken = seals.take(id, nobody()).await;
    assert!(
        matches!(taken, Err(LaunchProblem::NotOpened(_))),
        "{taken:?}"
    );
    assert!(seals.row(id).await.unwrap().is_some());
    assert!(seals.close(id, nobody()).await.unwrap());
    assert!(!seals.inner.folders.path(id).exists());

    std::fs::remove_dir_all(folder.join("held")).unwrap();
    seals.take(id, nobody()).await.unwrap();
    assert!(!folder.exists() && seals.row(id).await.unwrap().is_none());
    let cookies = seals.inner.folders.path(id).join("cookies");
    assert_eq!(std::fs::read(cookies).unwrap(), b"cookies");
}

#[tokio::test]
async fn a_disposable_profile_with_a_password_leaves_nothing_behind() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let (id, lock) = (profile(&seals).await, lockable(&seals).await);
    seals.give(id, &lock, nobody()).await.unwrap();
    let rows = seals.inner.store.profiles();
    let dispose = |card: &mut ProfileCard| card.kind = ProfileKind::Disposable;
    let copy = rows.duplicate(id, identity(), dispose).await.unwrap().id;
    let folder = seals.inner.folders.path(copy);
    for _ in 0..2 {
        seals.open(copy, nobody()).await.unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        seals.touched(copy);
        std::fs::write(folder.join("cookies"), "cookies").unwrap();
        assert!(seals.close(copy, nobody()).await.unwrap());
        assert!(!folder.exists() && archives(&seals, copy).is_empty());
    }

    // What has not gone at once goes at the next start: nobody has forgotten that it lies open.
    seals.open(copy, nobody()).await.unwrap();
    seals.touched(copy);
    let way_out = desk.dir.path().join("profiles/.purge");
    std::fs::remove_dir_all(&way_out).unwrap();
    std::fs::write(&way_out, "").unwrap();
    assert!(seals.close(copy, nobody()).await.is_err());
    std::fs::remove_file(way_out).unwrap();
    seals.inner.store.clone().close().await.unwrap();
    let seals = desk.start().await;
    assert_eq!(seals.left_open().await, [copy]);
    assert!(seals.close(copy, nobody()).await.unwrap());
    assert!(!folder.exists());
}

/// Not even before the program has tidied up after the last run.
#[tokio::test]
async fn a_profile_that_was_not_quite_brought_in_has_its_data() {
    let desk = Desk::new();
    let seals = desk.start().await;
    let id = profile(&seals).await;
    let folders = &seals.inner.folders;
    assert_eq!(folders.set_aside(vec![id]), [id]);
    seals.open(id, nobody()).await.unwrap();
    assert!(folders.path(id).join("cookies").exists() && !folders.is_aside(id));
}
