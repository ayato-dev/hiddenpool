//! The base of addresses on its way from a small server on this computer to the disk.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use std::collections::HashMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use flate2::Compression;
use flate2::write::GzEncoder;
use hp_domain::engine::InstallProblem;
use hp_domain::geo::GeoBaseState;
use hp_engines::{GeoFiles, GeoPaths, Line, Opening, WayOut};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

/// 2026-12-22.
const TODAY: i64 = 1_797_897_600_000;

/// No proxy in between.
struct Straight;

impl WayOut for Straight {
    fn open(&self) -> Opening<'_> {
        Box::pin(async { Line::straight(CancellationToken::new()) })
    }
}

fn packed(text: &str) -> Vec<u8> {
    let mut packer = GzEncoder::new(Vec::new(), Compression::fast());
    packer.write_all(text.as_bytes()).unwrap();
    packer.finish().unwrap()
}

/// Serves these files and answers 404 to everything else.
async fn serve(files: HashMap<String, Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = vec![0; 4096];
            let length = stream.read(&mut request).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..length]).into_owned();
            let mut words = request.split(' ');
            let (method, path) = (words.next().unwrap(), words.next().unwrap());
            let answer = match files.get(path.trim_start_matches('/')) {
                Some(file) => {
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n", file.len());
                    let body = if method == "HEAD" { &[][..] } else { file };
                    [head.as_bytes(), b"Connection: close\r\n\r\n", body].concat()
                }
                None => b"HTTP/1.1 404 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
            };
            let _ = stream.write_all(&answer).await;
            let _ = stream.shutdown().await;
        }
    });
    url
}

fn month(month: &str, cities: &str) -> HashMap<String, Vec<u8>> {
    HashMap::from([
        (format!("dbip-city-lite-{month}.mmdb.gz"), packed(cities)),
        (format!("dbip-asn-lite-{month}.mmdb.gz"), packed("networks")),
    ])
}

struct Setup {
    dir: TempDir,
    files: GeoFiles,
    told: Arc<Mutex<u32>>,
}

fn setup(url: &str) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let told = Arc::new(Mutex::new(0));
    let count = Arc::clone(&told);
    let (folder, downloads) = (dir.path().join("geo"), dir.path().join("downloads"));
    let files = GeoFiles::from_source(url, folder, downloads, Arc::new(Straight), move || {
        *count.lock().unwrap() += 1;
    });
    Setup { dir, files, told }
}

fn is_good(paths: &GeoPaths) -> bool {
    std::fs::read_to_string(&paths.cities).is_ok_and(|text| text.starts_with("cities"))
}

fn names(folder: PathBuf) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn the_newest_month_that_is_out_is_brought() {
    let setup = setup(&serve(month("2026-11", "cities of November")).await);
    assert_eq!(setup.files.state(), GeoBaseState::Missing);
    setup.files.bring(TODAY, is_good).await;
    let ready = GeoBaseState::Ready {
        month: "2026-11".to_owned(),
    };
    assert_eq!(setup.files.state(), ready);
    assert!(*setup.told.lock().unwrap() >= 2);
    let paths = setup.files.paths().unwrap();
    assert_eq!(
        std::fs::read_to_string(paths.cities).unwrap(),
        "cities of November"
    );
    assert_eq!(
        names(setup.dir.path().join("downloads")),
        Vec::<String>::new()
    );

    // The next one takes its place, and the old one goes, but not that of the person.
    let own = setup.dir.path().join("geo/GeoLite2-City.mmdb");
    std::fs::write(&own, "").unwrap();
    let next = GeoFiles::from_source(
        &serve(month("2026-12", "cities of December")).await,
        setup.dir.path().join("geo"),
        setup.dir.path().join("downloads"),
        Arc::new(Straight),
        || {},
    );
    assert_eq!(next.state(), ready);
    next.bring(TODAY, is_good).await;
    let place = setup.dir.path().join("geo");
    assert_eq!(
        names(place),
        [
            "GeoLite2-City.mmdb",
            "dbip-asn-lite-2026-12.mmdb",
            "dbip-city-lite-2026-12.mmdb"
        ]
    );
}

/// Every profile that opens waits for the one base.
#[tokio::test]
async fn whoever_waits_hears_of_the_base_that_has_come() {
    let setup = setup(&serve(month("2026-12", "cities of December")).await);
    let waits = async {
        while !matches!(setup.files.state(), GeoBaseState::Downloading { .. }) {
            tokio::task::yield_now().await;
        }
        setup.files.arrived().await
    };
    let (state, ()) = tokio::join!(waits, setup.files.bring(TODAY, is_good));
    let ready = GeoBaseState::Ready {
        month: "2026-12".to_owned(),
    };
    assert_eq!(state, ready);
}

#[tokio::test]
async fn what_is_not_a_base_is_not_kept() {
    let setup = setup(&serve(month("2026-12", "<html>please pay</html>")).await);
    setup.files.bring(TODAY, is_good).await;
    let failed = GeoBaseState::Failed {
        problem: InstallProblem::WrongFile,
    };
    assert_eq!(setup.files.state(), failed);
    assert_eq!(setup.files.paths(), None);
    assert_eq!(names(setup.dir.path().join("geo")), Vec::<String>::new());
}

#[tokio::test]
async fn a_base_that_was_damaged_is_brought_again() {
    let setup = setup(&serve(month("2026-12", "cities of December")).await);
    let place = setup.dir.path().join("geo");
    std::fs::create_dir(&place).unwrap();
    for name in ["dbip-asn-lite-2026-12.mmdb", "dbip-city-lite-2026-12.mmdb"] {
        std::fs::write(place.join(name), "").unwrap();
    }
    setup.files.bring(TODAY, is_good).await;
    let ready = GeoBaseState::Ready {
        month: "2026-12".to_owned(),
    };
    assert_eq!(setup.files.state(), ready);
    assert!(is_good(&setup.files.paths().unwrap()));
}

/// Nobody could press a button for a base that only seems to be here.
#[tokio::test]
async fn a_damaged_base_does_not_serve_while_no_other_can_be_had() {
    let setup = setup(&serve(HashMap::new()).await);
    let place = setup.dir.path().join("geo");
    std::fs::create_dir(&place).unwrap();
    for name in ["dbip-asn-lite-2026-11.mmdb", "dbip-city-lite-2026-11.mmdb"] {
        std::fs::write(place.join(name), "").unwrap();
    }
    setup.files.bring(TODAY, is_good).await;
    let failed = GeoBaseState::Failed {
        problem: InstallProblem::Refused,
    };
    assert_eq!(setup.files.state(), failed);
}

#[tokio::test]
async fn an_old_base_serves_while_no_newer_one_can_be_had() {
    let setup = setup(&serve(HashMap::new()).await);
    setup.files.bring(TODAY, is_good).await;
    let failed = GeoBaseState::Failed {
        problem: InstallProblem::Refused,
    };
    assert_eq!(setup.files.state(), failed);

    let place = setup.dir.path().join("geo");
    for name in ["dbip-asn-lite-2025-01.mmdb", "dbip-city-lite-2025-01.mmdb"] {
        std::fs::write(place.join(name), "cities").unwrap();
    }
    setup.files.bring(TODAY, is_good).await;
    let ready = GeoBaseState::Ready {
        month: "2025-01".to_owned(),
    };
    assert_eq!(setup.files.state(), ready);
}
