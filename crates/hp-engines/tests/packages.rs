//! Versions on their way from a small server on this computer to the disk.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use std::io::{Cursor, Write as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use hp_domain::engine::{EngineState, EngineVersion, InstallProblem};
use hp_domain::profile::{EngineId, VersionId};
use hp_engines::{ENGINES, EngineIndex, Line, Opening, Packages, PackagesError, WayOut};
use hp_platform::paths::canonical_root;
use hp_platform::process::{SpawnSpec, environment_without, spawn};
use serde_json::json;
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use zip::write::SimpleFileOptions;

const VERSION: &str = "1.0";
const ENGINE: EngineId = EngineId::CAMOUCAT;

fn id_of(version: &str) -> VersionId {
    version.to_owned().try_into().unwrap()
}

fn the_version() -> VersionId {
    id_of(VERSION)
}

/// No proxy in between.
#[derive(Default)]
struct Straight {
    left: Mutex<CancellationToken>,
}

impl Straight {
    /// The person chooses another way.
    fn leave(&self) {
        std::mem::take(&mut *self.left.lock().unwrap()).cancel();
    }
}

impl WayOut for Straight {
    fn open(&self) -> Opening<'_> {
        let left = self.left.lock().unwrap().clone();
        Box::pin(async { Line::straight(left) })
    }
}

fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Something that does not get smaller, so that a download takes more than one piece.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 1u32;
    std::iter::repeat_with(|| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state.to_be_bytes()[0]
    })
    .take(length)
    .collect()
}

fn hash(bytes: &[u8]) -> String {
    hp_platform::digits::hex(&Sha256::digest(bytes))
}

/// How the server treats the first requests; later ones get everything they ask for.
#[derive(Debug, Clone, Copy)]
enum Mood {
    /// Sends this many bytes and hangs up.
    BreaksOffAfter(usize),
    /// Sends this many bytes and says nothing more.
    FallsSilentAfter(usize),
    Refuses,
    /// Sends the whole file whatever is asked for.
    IgnoresRanges,
}

struct Server {
    url: String,
    /// The first byte each request asked for.
    asked_from: Arc<Mutex<Vec<usize>>>,
}

async fn serve(content: Vec<u8>, moods: Vec<Mood>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/browser.zip", listener.local_addr().unwrap());
    let asked_from = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&asked_from);
    tokio::spawn(async move {
        let mut moods = moods.into_iter();
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (content, mood, log) = (content.clone(), moods.next(), Arc::clone(&log));
            tokio::spawn(async move {
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    if socket.read(&mut byte).await.unwrap_or(0) == 0 {
                        return;
                    }
                    request.push(byte[0]);
                }
                let request = String::from_utf8(request).unwrap().to_lowercase();
                let from: usize = request.split_once("range: bytes=").map_or(0, |(_, rest)| {
                    rest.split('-').next().unwrap().parse().unwrap()
                });
                log.lock().unwrap().push(from);
                let size = content.len();
                let (status, range, body) = match mood {
                    Some(Mood::Refuses) => ("404 Not Found", String::new(), &content[..0]),
                    Some(Mood::IgnoresRanges) => ("200 OK", String::new(), &content[..]),
                    _ if from > 0 => (
                        "206 Partial Content",
                        format!("Content-Range: bytes {from}-{}/{size}\r\n", size - 1),
                        &content[from..],
                    ),
                    _ => ("200 OK", String::new(), &content[..]),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{range}Connection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all(head.as_bytes()).await.unwrap();
                let sent = match mood {
                    Some(Mood::BreaksOffAfter(count) | Mood::FallsSilentAfter(count)) => {
                        count.min(body.len())
                    }
                    _ => body.len(),
                };
                // The other side may hang up first.
                let _ = socket.write_all(&body[..sent]).await;
                let _ = socket.flush().await;
                if matches!(mood, Some(Mood::FallsSilentAfter(_))) {
                    std::future::pending::<()>().await;
                }
            });
        }
    });
    Server { url, asked_from }
}

struct Shop {
    packages: Packages,
    dir: TempDir,
    told: Arc<AtomicUsize>,
    way: Arc<Straight>,
}

/// What the list of versions claims about the archive.
struct Claims {
    sha256: String,
    entries: usize,
    unpacked_size: u64,
    executable_sha256: Option<String>,
}

impl Claims {
    fn of(archive: &[u8]) -> Self {
        let mut zip = zip::ZipArchive::new(Cursor::new(archive)).unwrap();
        let sizes: u64 = (0..zip.len())
            .map(|ix| zip.by_index(ix).unwrap().size())
            .sum();
        Self {
            sha256: hash(archive),
            entries: zip.len(),
            unpacked_size: sizes,
            executable_sha256: None,
        }
    }
}

fn index(url: &str, size: usize, claims: &Claims) -> EngineIndex {
    let document = json!({ "schema": 1, "components": [{
        "id": "camoucat", "name": "Camoucat", "based_on": "Firefox", "version": VERSION,
        "browser_version": "1", "recommended": true, "license": "MPL-2.0",
        "source_url": "https://example.invalid", "platforms": { hp_engines::PLATFORM: {
            "url": url, "size": size, "sha256": claims.sha256, "archive_root": "app",
            "executable": "browser.exe", "executable_sha256": claims.executable_sha256,
            "unpacked_size": claims.unpacked_size, "entries": claims.entries,
        } },
    }] });
    EngineIndex::parse(&document.to_string()).unwrap()
}

fn shop_in(dir: TempDir, index: EngineIndex) -> Shop {
    let told = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&told);
    let way = Arc::new(Straight::default());
    let packages = Packages::new(
        index,
        dir.path().join(ENGINES),
        dir.path().join("downloads"),
        way.clone(),
        move || {
            count.fetch_add(1, Ordering::SeqCst);
        },
    );
    Shop {
        packages,
        dir,
        told,
        way,
    }
}

impl Shop {
    fn version(&self) -> EngineVersion {
        self.packages.list().remove(0)
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join(ENGINES).join("camoucat").join(VERSION)
    }

    fn part(&self) -> PathBuf {
        self.dir.path().join("downloads/camoucat-1.0.zip.part")
    }

    async fn until(&self, wanted: impl Fn(EngineState) -> bool) -> EngineState {
        for _ in 0..1000 {
            let state = self.version().state;
            if wanted(state) {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("still {:?}", self.version().state);
    }

    async fn install(&self) -> EngineState {
        self.packages.install(&ENGINE, &the_version()).unwrap();
        self.until(|state| !state.is_busy()).await
    }
}

fn good_archive() -> Vec<u8> {
    archive(&[
        ("app/browser.exe", &noise(200_000)),
        ("app/data/a b.txt", b"hello"),
    ])
}

/// A server with the archive and a shop that knows about it.
async fn open(content: Vec<u8>, moods: Vec<Mood>) -> (Shop, Server) {
    let claims = Claims::of(&content);
    let size = content.len();
    let server = serve(content, moods).await;
    let index = index(&server.url, size, &claims);
    (shop_in(tempfile::tempdir().unwrap(), index), server)
}

#[tokio::test]
async fn a_version_is_downloaded_installed_and_removed() {
    let (shop, _server) = open(good_archive(), vec![]).await;
    assert_eq!(shop.version().state, EngineState::Available);
    let missing = shop.packages.trusted_executable(&ENGINE, &the_version());
    assert!(
        matches!(missing, Err(PackagesError::NotInstalled { .. })),
        "{missing:?}"
    );

    assert_eq!(shop.install().await, EngineState::Installed);
    let program = shop
        .packages
        .trusted_executable(&ENGINE, &the_version())
        .unwrap();
    assert_eq!(std::fs::read(&program).unwrap(), noise(200_000));
    assert_eq!(
        std::fs::read(shop.folder().join("app/data/a b.txt")).unwrap(),
        b"hello"
    );
    assert!(!shop.part().exists(), "the archive is not needed any more");
    assert!(shop.told.load(Ordering::SeqCst) >= 3);

    // Another start of the program finds it.
    let again = shop_in(shop.dir, shop.packages.index().clone());
    assert_eq!(again.version().state, EngineState::Installed);
    again
        .packages
        .remove(&ENGINE, &the_version())
        .await
        .unwrap();
    assert_eq!(again.version().state, EngineState::Available);
    assert!(!again.folder().exists());
    let gone = again.packages.remove(&ENGINE, &the_version()).await;
    assert!(
        matches!(gone, Err(PackagesError::NotInstalled { .. })),
        "{gone:?}"
    );
}

/// Nobody unpacks it but Windows.
#[tokio::test]
async fn an_installer_for_windows_stays_as_it_is() {
    let installer = [&[0xd0, 0xcf, 0x11, 0xe0], noise(200_000).as_slice()].concat();
    let claims = Claims {
        sha256: hash(&installer),
        entries: 1,
        unpacked_size: installer.len() as u64,
        executable_sha256: Some(hash(&installer)),
    };
    let server = serve(installer.clone(), vec![]).await;
    let index = index(&server.url, installer.len(), &claims);
    let shop = shop_in(tempfile::tempdir().unwrap(), index);
    assert_eq!(shop.install().await, EngineState::Installed);
    let program = shop
        .packages
        .trusted_executable(&ENGINE, &the_version())
        .unwrap();
    assert_eq!(std::fs::read(program).unwrap(), installer);
}

#[tokio::test]
async fn a_broken_download_goes_on_from_where_it_stopped() {
    let content = good_archive();
    let moods = vec![Mood::BreaksOffAfter(70_000), Mood::BreaksOffAfter(50_000)];
    let (shop, server) = open(content, moods).await;
    assert_eq!(shop.install().await, EngineState::Installed);
    let asked = server.asked_from.lock().unwrap().clone();
    assert_eq!(asked, [0, 70_000, 120_000]);
}

#[tokio::test]
async fn a_server_that_cannot_continue_sends_everything_again() {
    let moods = vec![Mood::BreaksOffAfter(70_000), Mood::IgnoresRanges];
    let (shop, _server) = open(good_archive(), moods).await;
    assert_eq!(shop.install().await, EngineState::Installed);
}

#[tokio::test]
async fn a_new_way_out_takes_over_what_is_being_loaded() {
    let moods = vec![Mood::FallsSilentAfter(80_000)];
    let (shop, server) = open(good_archive(), moods).await;
    shop.packages.install(&ENGINE, &the_version()).unwrap();
    shop.until(|state| matches!(state, EngineState::Downloading { done } if done >= 80_000))
        .await;
    shop.way.leave();
    let done = shop.until(|state| !state.is_busy()).await;
    assert_eq!(done, EngineState::Installed);
    assert_eq!(*server.asked_from.lock().unwrap(), [0, 80_000]);
}

#[tokio::test]
async fn a_pause_keeps_what_has_arrived_and_a_cancel_does_not() {
    let moods = vec![
        Mood::FallsSilentAfter(80_000),
        Mood::FallsSilentAfter(10_000),
    ];
    let (shop, server) = open(good_archive(), moods).await;
    shop.packages.install(&ENGINE, &the_version()).unwrap();
    shop.until(|state| matches!(state, EngineState::Downloading { done } if done >= 80_000))
        .await;
    // Asking again while it goes on is the same request.
    shop.packages.install(&ENGINE, &the_version()).unwrap();
    let busy = shop.packages.remove(&ENGINE, &the_version()).await;
    assert!(matches!(busy, Err(PackagesError::Busy { .. })), "{busy:?}");
    shop.packages.pause(&ENGINE, &the_version());
    let paused = shop.until(|state| !state.is_busy()).await;
    assert_eq!(paused, EngineState::Paused { done: 80_000 });

    shop.packages.install(&ENGINE, &the_version()).unwrap();
    shop.until(|state| matches!(state, EngineState::Downloading { done } if done >= 90_000))
        .await;
    assert_eq!(*server.asked_from.lock().unwrap(), [0, 80_000]);
    shop.packages.cancel(&ENGINE, &the_version());
    let cancelled = shop.until(|state| !state.is_busy()).await;
    assert_eq!(cancelled, EngineState::Available);
    assert!(!shop.part().exists());
}

#[tokio::test]
async fn a_paused_download_can_be_forgotten() {
    let (shop, _server) = open(good_archive(), vec![Mood::FallsSilentAfter(80_000)]).await;
    shop.packages.install(&ENGINE, &the_version()).unwrap();
    shop.until(|state| matches!(state, EngineState::Downloading { done } if done >= 80_000))
        .await;
    shop.packages.pause(&ENGINE, &the_version());
    shop.until(|state| matches!(state, EngineState::Paused { .. }))
        .await;
    shop.packages.cancel(&ENGINE, &the_version());
    assert_eq!(shop.version().state, EngineState::Available);
}

#[tokio::test]
async fn a_file_that_is_not_the_one_of_the_list_is_deleted() {
    let content = good_archive();
    let mut claims = Claims::of(&content);
    claims.sha256 = hash(b"something else");
    let size = content.len();
    let server = serve(content, vec![]).await;
    let shop = shop_in(
        tempfile::tempdir().unwrap(),
        index(&server.url, size, &claims),
    );
    let failed = EngineState::Failed(InstallProblem::WrongFile);
    assert_eq!(shop.install().await, failed);
    assert!(!shop.part().exists());
    assert!(!shop.folder().exists());
}

#[tokio::test]
async fn a_missing_file_is_not_asked_for_again() {
    let (shop, server) = open(good_archive(), vec![Mood::Refuses]).await;
    let failed = EngineState::Failed(InstallProblem::Refused);
    assert_eq!(shop.install().await, failed);
    assert_eq!(server.asked_from.lock().unwrap().len(), 1);
    // A person may try again, and then it works.
    assert_eq!(shop.install().await, EngineState::Installed);
}

#[tokio::test]
async fn an_archive_that_lies_about_itself_installs_nothing() {
    let honest = good_archive();
    let lies: Vec<(Vec<u8>, Claims)> = vec![
        // More inside than promised.
        (
            honest.clone(),
            Claims {
                unpacked_size: 1000,
                ..Claims::of(&honest)
            },
        ),
        (
            honest.clone(),
            Claims {
                entries: 1,
                ..Claims::of(&honest)
            },
        ),
        // Another program under the same name.
        (
            honest.clone(),
            Claims {
                executable_sha256: Some(hash(b"another")),
                ..Claims::of(&honest)
            },
        ),
        // A file outside the folder.
        {
            let evil = archive(&[("app/browser.exe", b"x"), ("../../evil.txt", b"x")]);
            let claims = Claims::of(&evil);
            (evil, claims)
        },
        // No program at all.
        {
            let empty = archive(&[("app/readme.txt", b"x")]);
            let claims = Claims::of(&empty);
            (empty, claims)
        },
    ];
    for (ix, (content, claims)) in lies.into_iter().enumerate() {
        let size = content.len();
        let server = serve(content, vec![]).await;
        let index = index(&server.url, size, &claims);
        let shop = shop_in(tempfile::tempdir().unwrap(), index);
        let state = shop.install().await;
        let failed = EngineState::Failed(InstallProblem::WrongFile);
        assert_eq!(state, failed, "{ix}");
        assert!(!shop.folder().exists(), "{ix}");
        assert!(!shop.dir.path().join("evil.txt").exists(), "{ix}");
        let engines = std::fs::read_dir(shop.dir.path().join(ENGINES).join("camoucat"));
        assert_eq!(engines.map_or(0, Iterator::count), 0, "{ix}");
    }
}

#[tokio::test]
async fn changed_files_are_noticed_and_can_be_installed_again() {
    let (shop, _server) = open(good_archive(), vec![]).await;
    shop.install().await;
    shop.packages.check(&ENGINE, &the_version()).unwrap();
    let state = shop.until(|state| !state.is_busy()).await;
    assert_eq!(state, EngineState::Installed);

    let program = shop.folder().join("app/browser.exe");
    std::fs::write(&program, b"another").unwrap();
    let changed = shop.packages.trusted_executable(&ENGINE, &the_version());
    assert!(
        matches!(changed, Err(PackagesError::Damaged { .. })),
        "{changed:?}"
    );
    std::fs::write(&program, noise(200_000)).unwrap();

    let damaged = shop.folder().join("app/data/a b.txt");
    std::fs::write(&damaged, b"HELLO").unwrap();
    shop.packages.check(&ENGINE, &the_version()).unwrap();
    let state = shop.until(|state| !state.is_busy()).await;
    assert_eq!(state, EngineState::Failed(InstallProblem::Damaged));

    assert_eq!(shop.install().await, EngineState::Installed);
    assert_eq!(std::fs::read(&damaged).unwrap(), b"hello");
}

#[tokio::test]
async fn what_is_still_held_does_not_stand_in_the_way() {
    let (shop, _server) = open(good_archive(), vec![]).await;
    shop.install().await;
    // Some program held a file, and the browser before is still not gone.
    let beside = |what: &str| shop.folder().with_file_name(format!(".{what}-{VERSION}"));
    for what in ["trash", "staging"] {
        std::fs::create_dir_all(beside(what).join("app")).unwrap();
        std::fs::write(beside(what).join("app/browser.exe"), b"held").unwrap();
    }
    std::fs::write(shop.folder().join("app/data/a b.txt"), b"HELLO").unwrap();
    assert_eq!(shop.install().await, EngineState::Installed);
    shop.packages.remove(&ENGINE, &the_version()).await.unwrap();
    assert_eq!(shop.version().state, EngineState::Available);
    assert!(beside("trash").join("app/browser.exe").exists());
}

/// Programs for a Mac have links inside, and files the system may run.
#[cfg(target_os = "macos")]
mod mac {
    use super::*;

    /// `links`: where each is, and what it says.
    fn bundle(links: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let mode = |mode| SimpleFileOptions::default().unix_permissions(mode);
        // The first: nothing may be written through it.
        for (name, target) in links {
            zip.add_symlink(*name, *target, mode(0o755)).unwrap();
        }
        zip.start_file("app/browser.exe", mode(0o755)).unwrap();
        zip.write_all(b"#!/bin/sh\nexec /bin/sleep 30\n").unwrap();
        zip.start_file("app/versions/1/data", mode(0o644)).unwrap();
        zip.write_all(b"hello").unwrap();
        zip.finish().unwrap().into_inner()
    }

    #[tokio::test]
    async fn links_and_permissions_stay_as_they_are() {
        use std::os::unix::fs::PermissionsExt as _;

        let links = [("app/data", "now/data"), ("app/now", "versions/1")];
        let (shop, _server) = open(bundle(&links), vec![]).await;
        assert_eq!(shop.install().await, EngineState::Installed);
        let app = shop.folder().join("app");
        assert_eq!(std::fs::read(app.join("data")).unwrap(), b"hello");
        assert_eq!(
            std::fs::read_link(app.join("now")).unwrap(),
            PathBuf::from("versions/1")
        );
        let mode = |name| app.join(name).metadata().unwrap().permissions().mode() & 0o111;
        assert_eq!((mode("browser.exe"), mode("versions/1/data")), (0o111, 0));

        shop.packages.check(&ENGINE, &the_version()).unwrap();
        let state = shop.until(|state| !state.is_busy()).await;
        assert_eq!(state, EngineState::Installed);
        std::fs::remove_file(app.join("now")).unwrap();
        std::os::unix::fs::symlink("versions/2", app.join("now")).unwrap();
        shop.packages.check(&ENGINE, &the_version()).unwrap();
        let state = shop.until(|state| !state.is_busy()).await;
        assert_eq!(state, EngineState::Failed(InstallProblem::Damaged));
    }

    #[tokio::test]
    async fn links_that_lead_out_or_nowhere_install_nothing() {
        for links in [
            &[("app/out", "/etc")][..],
            &[("app/out", "../../..")],
            &[("app/nowhere", "nothing")],
            &[("app/round", "round")],
            // Each of them looks harmless.
            &[
                ("app/versions/1/up", "../.."),
                ("app/versions/1/out", "up/../../.."),
            ],
            // The files after it would get out.
            &[("app/versions", "/tmp")],
        ] {
            let (shop, _server) = open(bundle(links), vec![]).await;
            let state = shop.install().await;
            assert!(
                matches!(state, EngineState::Failed(_)),
                "{links:?}: {state:?}"
            );
            assert!(!shop.folder().exists(), "{links:?}");
        }
    }

    #[tokio::test]
    async fn nothing_is_made_where_a_link_leads() {
        let elsewhere = tempfile::tempdir().unwrap();
        let links = [
            ("app/out", elsewhere.path().to_str().unwrap()),
            ("app/out/deep/program", "../../browser.exe"),
        ];
        let (shop, _server) = open(bundle(&links), vec![]).await;
        assert!(matches!(shop.install().await, EngineState::Failed(_)));
        assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    }
}

#[tokio::test]
async fn a_browser_that_runs_stays() {
    let (shop, server) = open(good_archive(), vec![]).await;
    shop.install().await;
    // Windows may have a short name for it.
    let program = canonical_root(&shop.folder(), false).unwrap();
    let program = program.join("app").join("browser.exe");
    let (long, args) = if cfg!(windows) {
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let args = &["-n", "30", "127.0.0.1"][..];
        (system.join("System32/ping.exe"), args)
    } else {
        ("/bin/sleep".into(), &["30"][..])
    };
    std::fs::copy(long, &program).unwrap();
    let long = SpawnSpec {
        program,
        args: args.iter().map(Into::into).collect(),
        env: environment_without(|_| false),
    };
    let running = spawn(long, false).await.unwrap();
    let refused = shop.packages.remove(&ENGINE, &the_version()).await;
    assert!(
        matches!(refused, Err(PackagesError::InUse { .. })),
        "{refused:?}"
    );
    // Neither is anything downloaded for a version that could not be replaced.
    let state = shop.install().await;
    assert_eq!(state, EngineState::Failed(InstallProblem::InUse));
    assert_eq!(server.asked_from.lock().unwrap().len(), 1);
    running.job.terminate().unwrap();
    running.process.exited().await.unwrap();
    shop.packages.remove(&ENGINE, &the_version()).await.unwrap();
    assert!(!shop.folder().exists());
}

#[tokio::test]
async fn a_version_that_left_the_list_is_still_there() {
    let (shop, _server) = open(good_archive(), vec![]).await;
    shop.install().await;
    let sample = EngineIndex::sample().unwrap();
    let later = shop_in(shop.dir, sample);
    let versions = later.packages.list();
    assert_eq!(versions.len(), 3);
    let old = versions
        .iter()
        .find(|version| version.version.as_str() == VERSION)
        .unwrap();
    assert_eq!(old.state, EngineState::Installed);
    assert!(!old.recommended);
    assert_eq!(old.installed_size, 200_005);
}

/// A disk that does not tell large letters from small ones finds it by another name too.
#[tokio::test]
async fn a_version_is_there_only_by_its_own_name() {
    let (shop, _server) = open(good_archive(), vec![]).await;
    shop.install().await;
    let other = id_of("1.0-a");
    std::fs::rename(shop.folder(), shop.folder().with_file_name("1.0-a")).unwrap();
    let packages = &shop.packages;
    let program = packages.trusted_executable(&ENGINE, &other);
    assert!(matches!(program, Err(PackagesError::NotInstalled { .. })));
    let removed = packages.remove(&ENGINE, &other).await;
    assert!(matches!(removed, Err(PackagesError::NotInstalled { .. })));
    assert!(!packages.is_known(&ENGINE, &other));
    assert!(packages.is_known(&ENGINE, &the_version()));
}

#[tokio::test]
async fn nobody_goes_back_to_an_older_browser() {
    let (shop, _server) = open(good_archive(), vec![]).await;
    let successor = |version: &str| shop.packages.successor(&ENGINE, Some(&id_of(version)));
    // The list has 1.0. The same browser in another build is no older one.
    for (version, wanted) in [
        ("0.9", Some(the_version())),
        ("0.9.7-beta.43", Some(the_version())),
        ("1.0-beta.43", Some(the_version())),
        ("1.0", None),
        ("1.0.1-beta.1", None),
        ("2.0", None),
    ] {
        assert_eq!(successor(version), wanted, "{version}");
        let newer = shop.packages.newer(&ENGINE, &id_of(version));
        assert_eq!(newer, wanted, "{version}");
        let is_ahead = shop.packages.is_ahead(&ENGINE, &id_of(version));
        assert_eq!(
            is_ahead,
            version != VERSION && wanted.is_none(),
            "{version}"
        );
    }
    assert_eq!(shop.packages.successor(&ENGINE, None), Some(the_version()));
}

#[tokio::test]
async fn the_rest_of_an_interrupted_installation_is_swept_away() {
    let (shop, _server) = open(good_archive(), vec![]).await;
    shop.install().await;
    let staging = shop.dir.path().join(ENGINES).join("camoucat/.staging-1.0");
    std::fs::create_dir_all(staging.join("app")).unwrap();
    std::fs::create_dir_all(shop.dir.path().join("downloads")).unwrap();
    std::fs::write(shop.part(), b"half").unwrap();
    shop.packages.tidy();
    assert!(!staging.exists());
    assert_eq!(shop.version().state, EngineState::Installed);
    assert!(shop.part().exists(), "a fresh download is kept");
}

/// The person may have chosen a folder for the data that has things of their own in it.
#[tokio::test]
async fn whatever_is_not_ours_stays_however_old_it_is() {
    let (shop, _server) = open(good_archive(), vec![]).await;
    let own = ["film.mkv", "film.mkv.part", "notes.zip"];
    let downloads = shop.dir.path().join("downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    let long_ago = SystemTime::now() - Duration::from_hours(15 * 24);
    for file in own
        .map(|name| downloads.join(name))
        .iter()
        .chain([&shop.part()])
    {
        let file = std::fs::File::create(file).unwrap();
        file.set_modified(long_ago).unwrap();
    }
    let project = shop.dir.path().join(ENGINES).join("my-project/.git");
    std::fs::create_dir_all(&project).unwrap();
    shop.packages.tidy();
    assert!(project.exists() && !shop.part().exists());
    for name in own {
        assert!(downloads.join(name).exists(), "{name}");
    }
}

#[test]
fn the_list_inside_the_program_is_in_order() {
    let index = EngineIndex::embedded().unwrap();
    for engine in [EngineId::ALIASMODE, EngineId::CAMOUCAT] {
        let entry = index.recommended(&engine).unwrap();
        let file = entry.file().unwrap();
        assert!(file.url.starts_with("https://github.com/"), "{}", file.url);
        assert!(file.unpacked_size > file.size);
    }
}

#[test]
fn a_list_that_cannot_be_trusted_is_refused() {
    let claims = Claims {
        sha256: hash(b"x"),
        entries: 1,
        unpacked_size: 1,
        executable_sha256: None,
    };
    let entry = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut document = json!({ "schema": 1, "components": [{
            "id": "camoucat", "name": "Camoucat", "based_on": "Firefox", "version": VERSION,
            "browser_version": "1", "recommended": true, "license": "MPL-2.0",
            "source_url": "https://example.invalid", "platforms": { hp_engines::PLATFORM: {
                "url": "https://example.invalid/a.zip", "size": 1, "sha256": claims.sha256,
                "archive_root": "", "executable": "browser.exe", "unpacked_size": 1, "entries": 1,
            } },
        }] });
        change(&mut document);
        EngineIndex::parse(&document.to_string())
    };
    assert!(entry(&|_| {}).is_ok());
    let changes: [&dyn Fn(&mut serde_json::Value); 5] = [
        &|document| document["schema"] = json!(2),
        &|document| document["components"][0]["version"] = json!("../1"),
        &|document| document["components"][0]["version"] = json!(".trash-1"),
        &|document| {
            document["components"][0]["platforms"][hp_engines::PLATFORM]["sha256"] = json!("ABC");
        },
        &|document| {
            let twice = document["components"][0].clone();
            document["components"].as_array_mut().unwrap().push(twice);
        },
    ];
    for (ix, change) in changes.iter().enumerate() {
        assert!(entry(change).is_err(), "{ix}");
    }
    // Another computer's files are not an error, they are just not for this one.
    let foreign = entry(&|document| {
        let platforms = &mut document["components"][0]["platforms"];
        *platforms = json!({ "linux-x64": platforms[hp_engines::PLATFORM] });
    });
    assert_eq!(foreign.unwrap().entries().len(), 0);
}
