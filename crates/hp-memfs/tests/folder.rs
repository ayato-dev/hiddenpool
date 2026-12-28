//! Real folders in memory. They need WinFsp: without it every test here passes and tells nothing,
//! so the machines of the project have to have it.
#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "helpers of integration tests")]

use std::fs::{self, File};
use std::io::{ErrorKind, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use hp_domain::memory::InMemory;
use hp_platform::memory::{Keeper, NotCovered, cover, offer, uncover};
use hp_platform::os::space;
use hp_platform::process::{SpawnSpec, environment_without, spawn};
use hp_platform::test_support::lead;

const PATIENCE: Duration = Duration::from_millis(500);

fn is_offered(folder: &Path) -> bool {
    let is_offered = offer(folder) == InMemory::Yes;
    assert!(
        is_offered || std::env::var_os("CI").is_none(),
        "WinFsp is not there"
    );
    is_offered
}

fn keeper(folder: &Path) -> SpawnSpec {
    SpawnSpec {
        program: env!("CARGO_BIN_EXE_keeper").into(),
        args: vec![folder.into(), PATIENCE.as_millis().to_string().into()],
        env: environment_without(|_| false),
    }
}

async fn covered(folder: &Path) -> Keeper {
    fs::create_dir(folder).unwrap();
    cover(folder, keeper(folder)).await.unwrap().unwrap()
}

fn until_gone(folder: &Path) {
    let since = Instant::now();
    while fs::symlink_metadata(folder).is_ok() {
        assert!(since.elapsed() < Duration::from_secs(10), "it stays");
        std::thread::sleep(PATIENCE / 10);
    }
}

#[tokio::test]
async fn what_lies_in_memory_is_gone_with_it() {
    let folder = tempfile::tempdir().unwrap();
    // As the folder of a person may be called.
    let place = folder.path().join("Данные профиля");
    uncover(&place).unwrap();
    fs::create_dir(&place).unwrap();
    // One on the disk is left alone.
    uncover(&place).unwrap();
    assert!(place.is_dir() && Keeper::over(&place).await.is_none());
    fs::remove_dir(&place).unwrap();
    if !is_offered(folder.path()) {
        return;
    }
    let keeper = covered(&place).await;
    assert!(!keeper.is_gone() && Keeper::over(&place).await.is_some());
    // It looks as large as the disk around it.
    let [inside, outside] = [&place, folder.path()].map(|at| space(at).unwrap().whole);
    assert_eq!(inside, outside);
    fs::create_dir(place.join("browser")).unwrap();
    let cookies = place.join("browser").join("Cookies");
    fs::write(&cookies, "secret").unwrap();
    assert_eq!(fs::read_to_string(&cookies).unwrap(), "secret");
    // A browser that does not end keeps nothing alive.
    let open = File::open(&cookies).unwrap();
    uncover(&place).unwrap();
    assert!(fs::symlink_metadata(&place).is_err() && keeper.is_gone());
    drop(open);
    tokio::time::timeout(PATIENCE, keeper.gone()).await.unwrap();
    // And another one takes the place.
    drop(covered(&place).await);
    assert_eq!(fs::read_dir(&place).unwrap().count(), 0);
}

/// The program may end or fall over while the browser goes on.
#[tokio::test]
async fn it_stays_while_somebody_uses_it_and_no_longer() {
    let folder = tempfile::tempdir().unwrap();
    if !is_offered(folder.path()) {
        return;
    }
    let place = folder.path().join("a");
    let keeper = covered(&place).await;
    std::thread::sleep(PATIENCE * 3);
    // The program has gone, and the browser has a file open.
    let mut file = File::create(place.join("lockfile")).unwrap();
    drop(keeper);
    std::thread::sleep(PATIENCE * 3);
    file.write_all(b"still here").unwrap();
    // The next start of the program finds it again.
    let found = Keeper::over(&place).await.unwrap();
    drop(file);
    std::thread::sleep(PATIENCE * 3);
    assert_eq!(fs::read(place.join("lockfile")).unwrap(), b"still here");
    drop(found);
    until_gone(&place);
}

#[tokio::test]
async fn many_folders_have_nothing_in_common() {
    let folder = tempfile::tempdir().unwrap();
    if !is_offered(folder.path()) {
        return;
    }
    let places: Vec<_> = (0..8).map(|i| folder.path().join(i.to_string())).collect();
    let begin = places.iter().map(|place| async {
        let keeper = covered(place).await;
        fs::write(place.join("mine"), place.as_os_str().as_encoded_bytes()).unwrap();
        keeper
    });
    let mut keepers = Vec::new();
    for keeper in begin {
        keepers.push(keeper.await);
    }
    uncover(&places[0]).unwrap();
    assert!(keepers[0].is_gone());
    for place in &places[1..] {
        let mine = fs::read(place.join("mine")).unwrap();
        assert_eq!(mine, place.as_os_str().as_encoded_bytes());
        assert_eq!(fs::read_dir(place).unwrap().count(), 1);
    }
    // Two do not share a place.
    let second = spawn(keeper(&places[1]), true).await.unwrap();
    assert_eq!(second.process.exited().await.unwrap(), 1);
    assert!(places[1].join("mine").is_file());
    for place in &places {
        uncover(place).unwrap();
    }
}

/// After a power cut the folder is still there and leads to a disk that is not.
#[test]
fn a_folder_that_leads_nowhere_makes_room() {
    let folder = tempfile::tempdir().unwrap();
    let [place, other] = ["a", "b"].map(|name| folder.path().join(name));
    fs::create_dir(&other).unwrap();
    lead(&place, &other).unwrap();
    fs::remove_dir(&other).unwrap();
    assert!(!place.exists() && fs::symlink_metadata(&place).is_ok());
    uncover(&place).unwrap();
    assert!(fs::symlink_metadata(&place).is_err());
}

#[tokio::test]
async fn a_process_that_does_not_do_it_is_told() {
    let folder = tempfile::tempdir().unwrap();
    if !is_offered(folder.path()) {
        return;
    }
    let place = folder.path().join("a");
    fs::create_dir(&place).unwrap();
    let wrong = SpawnSpec {
        args: Vec::new(),
        ..keeper(&place)
    };
    let refused = cover(&place, wrong).await;
    assert!(matches!(refused, Err(NotCovered::Failed(_))), "{refused:?}");
    // What is in a folder already is not hidden behind another one.
    fs::create_dir_all(place.join("browser")).unwrap();
    assert!(cover(&place, keeper(&place)).await.is_err());
    assert!(place.join("browser").is_dir());
}

/// When all threads that answer wait for something of the folder themselves, it stands still for good.
#[tokio::test]
async fn many_at_once_do_not_stop_each_other() {
    const PROGRAMS: usize = 64;
    const TIMES: usize = 100;
    let folder = tempfile::tempdir().unwrap();
    if !is_offered(folder.path()) {
        return;
    }
    let place = folder.path().join("a");
    let keeper = covered(&place).await;
    let programs: Vec<_> = (0..PROGRAMS)
        .map(|number| {
            let file = place.join((number % 8).to_string());
            std::thread::spawn(move || {
                let mark = format!("{}:Zone.Identifier", file.display());
                for time in 0..TIMES {
                    // Others work with the same file, so any of these may be refused.
                    let _ = fs::write(&file, vec![1; time * 100]);
                    let _ = File::open(&mark);
                    let _ = fs::read(&file);
                    let _ = match (time + number) % 16 {
                        0 => fs::remove_file(&file),
                        1 => fs::rename(&file, file.with_extension("old")),
                        _ => Ok(()),
                    };
                }
            })
        })
        .collect();
    let are_done_in = |time: Duration| {
        let since = Instant::now();
        while !programs.iter().all(std::thread::JoinHandle::is_finished) {
            if since.elapsed() > time {
                return false;
            }
            std::thread::sleep(PATIENCE / 10);
        }
        true
    };
    let are_done = are_done_in(Duration::from_secs(30));
    keeper.end().unwrap();
    assert!(are_done_in(Duration::from_secs(20)), "the end frees nobody");
    assert!(are_done, "they wait for each other");
}

#[tokio::test]
async fn files_behave_as_on_a_disk() {
    let folder = tempfile::tempdir().unwrap();
    if !is_offered(folder.path()) {
        return;
    }
    let place = folder.path().join("a");
    let _keeper = covered(&place).await;
    let at = |name: &str| place.join(name);
    let mut file = File::options()
        .create_new(true)
        .read(true)
        .write(true)
        .open(at("data"))
        .unwrap();
    file.write_all(&vec![7; 100_000]).unwrap();
    file.sync_all().unwrap();
    assert_eq!(file.metadata().unwrap().len(), 100_000);
    file.set_len(50_000).unwrap();
    file.set_len(60_000).unwrap();
    file.seek(SeekFrom::Start(0)).unwrap();
    let mut whole = Vec::new();
    file.read_to_end(&mut whole).unwrap();
    assert!(whole[..50_000].iter().all(|byte| *byte == 7));
    assert!(whole.len() == 60_000 && whole[50_000..].iter().all(|byte| *byte == 0));
    // A name is free as soon as its file is deleted, whoever has it open.
    fs::remove_file(at("data")).unwrap();
    fs::write(at("DATA"), "new").unwrap();
    assert_eq!(file.metadata().unwrap().len(), 60_000);
    fs::write(at("other"), "other").unwrap();
    fs::rename(at("other"), at("data")).unwrap();
    assert_eq!(fs::read_to_string(at("data")).unwrap(), "other");
    // The time of a file is that of the last write, as soon as somebody asks.
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_hours(24);
    let mut file = File::options().append(true).open(at("data")).unwrap();
    file.set_modified(long_ago).unwrap();
    assert_eq!(
        fs::metadata(at("data")).unwrap().modified().unwrap(),
        long_ago
    );
    drop(file);
    file = File::options().append(true).open(at("data")).unwrap();
    file.write_all(b" and more").unwrap();
    assert!(fs::metadata(at("data")).unwrap().modified().unwrap() > long_ago);
    // A file has nothing beside its data, as on a memory card.
    assert!(fs::write(at("data:Zone.Identifier"), "mark").is_err());
    let names = fs::read_dir(&place).unwrap();
    let names: Vec<_> = names.map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(names, ["data"]);
    let missing = File::open(at("none")).unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    // More than any computer has.
    let refused = file.set_len(1 << 45).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::StorageFull);
    fs::create_dir_all(at("a/b/c")).unwrap();
    assert!(fs::remove_dir(at("a")).is_err());
    fs::remove_dir_all(at("a")).unwrap();
}
