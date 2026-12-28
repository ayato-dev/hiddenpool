//! Real browsers at the other end of a channel: `HIDDENPOOL_BROWSERS=<the folder with "engines">
//! cargo test -p hp-automation --all-features --test real -- --ignored --test-threads 1`.
//! Without a network; the windows stay beside the screen, and on a Mac there are none.
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::too_many_lines,
    clippy::unwrap_used,
    reason = "a broken helper must fail its test"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hp_automation::{Click, DriveError, Driver, Language, Tab};
use hp_domain::identity::{PhoneView, ScreenSize};
use hp_domain::page::{
    Condition, DialogKind, MouseButton, Outcome, Point, Scroll, Stage, Target, Travel,
};
use hp_platform::process::{Child, SpawnSpec, environment_without, spawn_with_channel};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy)]
enum Engine {
    AliasMode,
    Camoucat,
}

/// What a window, a frame inside it and a worker say, and what a promise gives.
const SCRIPT: &str = r"(async () => {
  const frame = document.createElement('iframe');
  (document.body ?? document.documentElement).append(frame);
  const code = 'postMessage([navigator.userAgent, navigator.hardwareConcurrency])';
  const worker = new Worker(URL.createObjectURL(new Blob([code])));
  const heard = await new Promise((done, fail) => {
    worker.onmessage = event => done(event.data);
    worker.onerror = event => fail(new Error('worker: ' + event.message));
    setTimeout(() => fail(new Error('the worker is silent')), 5000);
  });
  return { window: navigator.userAgent, frame: frame.contentWindow.navigator.userAgent,
           worker: heard[0], cores: heard[1], secure: isSecureContext, x: screenX,
           at: location.href, memory: navigator.deviceMemory ?? null,
           place: (await navigator.permissions.query({ name: 'geolocation' })).state };
})()";

#[cfg(target_os = "macos")]
mod here {
    pub const ENGINES: &str = "engines.noindex";
    pub const PROGRAMS: (&str, &str) = ("Chromium", "camoufox");
    pub const ALIASMODE: [&str; 3] = [
        "--fingerprint-platform=macos",
        "--headless=new",
        // Without it the browser writes into the keychain of the person.
        "--use-mock-keychain",
    ];
    pub const CAMOUCAT: &[&str] = &["-headless"];
}

#[cfg(not(target_os = "macos"))]
mod here {
    pub const ENGINES: &str = "engines";
    pub const PROGRAMS: (&str, &str) = ("chrome.exe", "camoufox.exe");
    pub const ALIASMODE: [&str; 2] = [
        "--fingerprint-platform=windows",
        "--window-position=-32000,-32000",
    ];
    pub const CAMOUCAT: &[&str] = &[];
}

fn program(engine: &str, name: &str) -> PathBuf {
    fn find(folder: &Path, name: &str) -> Option<PathBuf> {
        let mut folders = Vec::new();
        for entry in std::fs::read_dir(folder).ok()?.flatten() {
            let path = entry.path();
            if path.file_name().is_some_and(|file| file == name) {
                return Some(path);
            }
            folders.extend(path.is_dir().then_some(path));
        }
        folders.iter().find_map(|folder| find(folder, name))
    }
    let browsers = PathBuf::from(std::env::var_os("HIDDENPOOL_BROWSERS").unwrap());
    find(&browsers.join(here::ENGINES).join(engine), name).unwrap()
}

/// Two pages and what is in their frames, for whoever asks.
async fn site() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = vec![0; 8192];
                let length = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..length]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or("?");
                let (status, page) = match path {
                    "/" => ("200 OK", include_str!("site/index.html")),
                    "/frame" => ("200 OK", include_str!("site/frame.html")),
                    "/second" => ("200 OK", "<!doctype html><title>Second</title><h1>Two</h1>"),
                    "/corners" => ("200 OK", include_str!("site/corners.html")),
                    "/worker" => ("200 OK", include_str!("site/worker.js")),
                    "/headers" => ("200 OK", &*request),
                    _ => ("404 Not Found", ""),
                };
                let kind = if path == "/worker" {
                    "text/javascript"
                } else {
                    "text/html"
                };
                let length = page.len();
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\n\
                     Content-Length: {length}\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all((head + page).as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

/// The element of a snapshot whose line contains `words`.
async fn element(tab: &Tab, words: &str) -> Target {
    let snapshot = tab.snapshot(false, 400).await.unwrap();
    let line = snapshot.elements.lines().find(|line| line.contains(words));
    let line = line.unwrap_or_else(|| panic!("no {words:?} in\n{}", snapshot.elements));
    let number = line.split(' ').find_map(|word| word.parse().ok());
    Target::Element(number.unwrap_or_else(|| panic!("no number in {line:?}")))
}

async fn click(tab: &Tab, words: &str) -> Outcome {
    let target = element(tab, words).await;
    let clicked = tab.click(&target, &Click::default()).await;
    clicked.unwrap_or_else(|error| panic!("{words}: {error}"))
}

async fn log(tab: &Tab) -> String {
    let log = "document.querySelector('#log').textContent";
    let log = tab.evaluate(log, PATIENCE).await.unwrap();
    log.as_str().unwrap().to_owned()
}

async fn logged(tab: &Tab, words: &str) {
    for _ in 0..20 {
        if log(tab).await.contains(words) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no {words:?} in\n{}", log(tab).await);
}

fn css(selector: &str) -> Target {
    Target::Selector(selector.to_owned())
}

/// Everything a person does on a page, with the mouse and the keys.
async fn works_like_a_person(driver: &Driver) {
    let site = site().await;
    let tab: Arc<Tab> = driver.open().await.unwrap();
    tab.go(&site, Stage::Loaded, PATIENCE).await.unwrap();
    let since = Instant::now();
    let full = tab.snapshot(true, 400).await.unwrap();
    println!("{}\nafter {:?}", full.elements, since.elapsed());
    assert_eq!((full.title.as_str(), full.is_cut), ("A shop", false));
    assert!(!full.elements.contains("Nobody sees me"));
    assert!(tab.snapshot(false, 3).await.unwrap().is_cut);
    // Fields that are called like something a form knows of itself, and a line that is made up.
    assert!(full.elements.contains("- form \"Write to us\""));
    assert!(full.elements.contains("- button \"Send\""));
    let made_up = full
        .elements
        .lines()
        .find(|line| line.contains("\"Close the advert\""));
    assert_eq!(made_up, None);
    let text = tab.text().await.unwrap();
    println!("{text}");
    assert!(text.contains("# Log in") && text.contains("Some words to read."));

    // A field, `Shift`, a password that nobody reads back and a button that wakes up.
    let submit = element(&tab, "button \"Log in\"").await;
    let refused = tab.click(&submit, &Click::default()).await;
    assert!(
        matches!(refused, Err(DriveError::Disabled(_))),
        "{refused:?}"
    );
    let email = element(&tab, "\"Email\"").await;
    let written = tab.write(Some(&email), "Me+1@example.com", false, false);
    println!("{:?}", written.await.unwrap());
    let password = element(&tab, "\"Password\"").await;
    tab.write(Some(&password), "Se:cr_et", false, false)
        .await
        .unwrap();
    let snapshot = tab.snapshot(false, 400).await.unwrap().elements;
    assert!(
        snapshot.contains("value=<hidden>") && !snapshot.contains("Se:cr"),
        "{snapshot}"
    );
    tab.click(&submit, &Click::default()).await.unwrap();
    logged(&tab, "submit Me+1@example.com Se:cr_et").await;

    tab.write(Some(&css("#search")), "new words", true, true)
        .await
        .unwrap();
    logged(&tab, "search new words\n").await;
    let russian = "Щука, ёж\nend";
    tab.write(Some(&css("#notes")), russian, false, false)
        .await
        .unwrap();
    let long = "A long text that is pasted. ".repeat(20);
    tab.write(Some(&css("#rich")), &long, false, false)
        .await
        .unwrap();
    let rich = tab.evaluate(
        "document.querySelector('#rich').textContent.length",
        PATIENCE,
    );
    assert!(rich.await.unwrap().as_u64().unwrap() >= 550);
    let notes = tab.evaluate("document.querySelector('#notes').value", PATIENCE);
    assert_eq!(notes.await.unwrap(), russian);
    logged(&tab, "Щ/KeyO/79/S у/KeyE/69/ к/KeyR/82/").await;
    tab.write(Some(&css("#notes")), "", false, false)
        .await
        .unwrap();
    for chord in ["Shift+b", "Shift+1"] {
        tab.press(chord, 1).await.unwrap();
    }
    // Wherever the click has put the cursor.
    let notes = tab.evaluate("document.querySelector('#notes').value", PATIENCE);
    let notes = notes.await.unwrap();
    assert!(notes.as_str().unwrap().contains("B!"), "{notes}");
    let refused = tab.write(Some(&submit), "x", false, false).await;
    assert!(
        matches!(refused, Err(DriveError::NotEditable(_))),
        "{refused:?}"
    );

    // Lists, a hidden checkbox under its label, a card that only looks like a button.
    let country = css("#country");
    let (_, chosen) = tab.choose(&country, &["Japan".to_owned()]).await.unwrap();
    assert_eq!(chosen, ["Japan"]);
    logged(&tab, "country jp true").await;
    let refused = tab.choose(&country, &["France".to_owned()]).await;
    assert!(
        matches!(refused, Err(DriveError::NoOption(_))),
        "{refused:?}"
    );
    let wanted = ["Green".to_owned(), "White".to_owned()];
    let (_, chosen) = tab.choose(&css("#colors"), &wanted).await.unwrap();
    assert_eq!(chosen, wanted);
    click(&tab, "\"Remember me\"").await;
    logged(&tab, "remember true true").await;
    click(&tab, "\"A card\"").await;
    logged(&tab, "card true 1").await;
    logged(&tab, "moves true").await;
    click(&tab, "\"In the shadow\"").await;
    logged(&tab, "shadow true").await;
    let double = Click {
        count: 2,
        ..Click::default()
    };

    // Something lies over a button until it is closed.
    let under = element(&tab, "\"Under a cover\"").await;
    match tab.click(&under, &Click::default()).await {
        Err(DriveError::Covered(cover)) => assert_eq!(cover.name, "Close"),
        other => panic!("{other:?}"),
    }
    click(&tab, "\"Close\"").await;
    tab.click(&under, &double).await.unwrap();
    logged(&tab, "under true 2").await;

    // Questions of the page.
    let asked = click(&tab, "\"Alert\"").await.dialog.unwrap();
    assert_eq!(
        (asked.kind, asked.message.as_str()),
        (DialogKind::Alert, "Careful")
    );
    let refused = tab.snapshot(false, 10).await;
    assert!(matches!(refused, Err(DriveError::Asks(_))), "{refused:?}");
    assert!(tab.about().await.dialog.is_some());
    tab.answer(true, None).await.unwrap();
    logged(&tab, "alerted").await;
    assert!(click(&tab, "\"Confirm\"").await.dialog.is_some());
    tab.answer(false, None).await.unwrap();
    logged(&tab, "confirmed false").await;
    assert_eq!(tab.answer(true, None).await, Err(DriveError::NoQuestion));

    // A slider, a frame of the same site and one of another.
    let slider = tab.evaluate(
        "(() => { const r = document.querySelector('#slider').getBoundingClientRect();
           return [r.x + 8, r.x + r.width - 8, r.y + r.height / 2]; })()",
        PATIENCE,
    );
    let slider = slider.await.unwrap();
    let place = |x: usize| {
        let read = |index: usize| slider[index].as_f64().unwrap();
        Target::Point(hp_domain::page::Point {
            x: read(x),
            y: read(2),
        })
    };
    tab.drag(&place(0), &place(1)).await.unwrap();
    let volume = tab.evaluate("+document.querySelector('#slider').value", PATIENCE);
    assert!(volume.await.unwrap().as_f64().unwrap() > 90.);
    let log_now = log(&tab).await;
    let pressures = log_now.lines().filter(|line| line.starts_with("pressure"));
    assert_eq!(
        pressures.collect::<Vec<_>>(),
        ["pressure 0 0", "pressure 1 0.5"]
    );
    for frame in ["A frame", "A stranger"] {
        let snapshot = tab.snapshot(false, 400).await.unwrap().elements;
        let inside = snapshot.split(&format!("frame {frame:?}")).nth(1);
        let inside = inside.unwrap_or_else(|| panic!("no {frame:?} in\n{snapshot}"));
        let number = |words: &str| {
            let line = inside.lines().find(|line| line.contains(words)).unwrap();
            Target::Element(line.split(' ').find_map(|word| word.parse().ok()).unwrap())
        };
        let (card, pay) = (number("Card number"), number("\"Pay\""));
        tab.write(Some(&card), "42", false, false).await.unwrap();
        tab.click(&pay, &Click::default()).await.unwrap();
        let snapshot = tab.snapshot(true, 400).await.unwrap().elements;
        let inside = snapshot.split(&format!("frame {frame:?}")).nth(1).unwrap();
        assert!(inside.contains("paid 42 true"), "{snapshot}");
    }

    // Far down, by itself and by hand.
    click(&tab, "\"Far away\"").await;
    logged(&tab, "far true 1").await;
    let view = tab.scroll(&Scroll::Top).await.unwrap();
    assert!(view.top < 1., "{view:?}");
    let view = tab
        .scroll(&Scroll::By {
            down: 300.,
            right: 0.,
        })
        .await
        .unwrap();
    assert!((150. ..600.).contains(&view.top), "{view:?}");
    let view = tab.scroll(&Scroll::Bottom).await.unwrap();
    assert!(view.top + view.height > view.whole - 5., "{view:?}");
    let picture = tab.picture(640).await.unwrap();
    assert_eq!(&picture.jpeg[..3], [0xff, 0xd8, 0xff]);
    assert!((picture.scale - view.width / 640.).abs() < 0.01);
    println!("a picture of {} bytes", picture.jpeg.len());
    assert_eq!(tab.press("Control+v", 1).await, Err(DriveError::Clipboard));
    assert!(!log(&tab).await.contains("false move"));

    // Another page, back and forward, and a tab the page has opened.
    let old = element(&tab, "\"Second page\"").await;
    let went = click(&tab, "\"Second page\"").await;
    assert!(
        went.has_navigated && went.url.ends_with("/second"),
        "{went:?}"
    );
    let refused = tab.click(&old, &Click::default()).await;
    assert!(matches!(refused, Err(DriveError::Stale(_))), "{refused:?}");
    let patience = Duration::from_secs(20);
    assert!(
        tab.travel(Travel::Back, Stage::Loaded, patience)
            .await
            .unwrap()
    );
    assert_eq!(tab.about().await.title, "A shop");
    assert!(
        tab.travel(Travel::Forward, Stage::Loaded, patience)
            .await
            .unwrap()
    );
    assert!(
        !tab.travel(Travel::Forward, Stage::Loaded, patience)
            .await
            .unwrap()
    );
    assert!(
        tab.travel(Travel::Reload, Stage::Loaded, patience)
            .await
            .unwrap()
    );
    tab.go(&site, Stage::Ready, PATIENCE).await.unwrap();
    let went = click(&tab, "\"In a new tab\"").await;
    let opened = driver.tab(went.opened_tab.expect("a new tab")).unwrap();
    let second = Condition::Text("Two".to_owned());
    opened.wait(&second, patience).await.unwrap();
    let about = opened.about().await;
    assert!(
        about.is_active && about.url.ends_with("/second"),
        "{about:?}"
    );
    let count = driver.tabs().len();
    opened.close().await.unwrap();
    assert_eq!(driver.tabs().len(), count - 1);
    assert_eq!(opened.text().await, Err(DriveError::Closed));

    // What does not work says why.
    let soon = Duration::from_millis(600);
    let never = Condition::Seen("#never".to_owned());
    assert!(matches!(
        tab.wait(&never, soon).await,
        Err(DriveError::Silent(_))
    ));
    let nothing = tab.click(&css("#never"), &Click::default()).await;
    assert_eq!(nothing, Err(DriveError::NoMatch("#never".to_owned())));
    // Nobody listens there any more.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed = format!("http://{}/", listener.local_addr().unwrap());
    drop(listener);
    let nowhere = tab.go(&closed, Stage::Loaded, patience).await;
    assert!(
        matches!(nowhere, Err(DriveError::NotThere(_))),
        "{nowhere:?}"
    );
    let right = Click {
        button: MouseButton::Right,
        ..Click::default()
    };
    let at = Target::Point(hp_domain::page::Point { x: 100., y: 100. });
    tab.click(&at, &right).await.unwrap();
}

/// What the browser itself knows of the phone from its start.
fn machine_of_an_iphone(agent: &str) -> String {
    let machine = serde_json::json!({
        "id": "hp-test",
        "browser": { "user_agent": agent },
        "platform": {
            "name": "iOS",
            "navigator_platform": "iPhone",
            "version": "26.2.0",
            "architecture": "",
            "bitness": "",
            "model": "iPhone",
            "mobile": true,
            "form_factors": ["Mobile"],
            "wow64": false,
        },
    });
    STANDARD.encode(machine.to_string())
}

/// A started browser and whoever drives it.
async fn started(engine: Engine, phone: Option<PhoneView>) -> (Child, Driver, TempDir) {
    let since = Instant::now();
    let data = tempfile::tempdir().unwrap();
    let folder = data.path().display().to_string();
    let (program, args, language) = match engine {
        Engine::AliasMode => {
            let iphone = phone.as_ref().and_then(|phone| phone.iphone.as_ref());
            let fingerprint = match iphone {
                Some(agent) => format!("--apostate-profile={}", machine_of_an_iphone(agent)),
                None => "--fingerprint=07070707070707070707070707070707".into(),
            };
            let mut args = vec![
                format!("--user-data-dir={folder}"),
                "--no-first-run".into(),
                "--no-default-browser-check".into(),
                fingerprint,
                "--proxy-server=socks5://127.0.0.1:9".into(),
                "--remote-debugging-pipe".into(),
            ];
            args.extend(here::ALIASMODE.map(str::to_owned));
            let program = program("aliasmode", here::PROGRAMS.0);
            (program, args, Language::Cdp)
        }
        Engine::Camoucat => {
            let settings = "user_pref(\"network.proxy.type\", 1);\n\
                user_pref(\"network.proxy.socks\", \"127.0.0.1\");\n\
                user_pref(\"network.proxy.socks_port\", 9);\n";
            std::fs::write(data.path().join("user.js"), settings).unwrap();
            let args = [
                "-no-remote",
                "-profile",
                &folder,
                "-wait-for-browser",
                "-juggler-pipe",
            ];
            let args = args.iter().chain(here::CAMOUCAT).chain(&["about:blank"]);
            (
                program("camoucat", here::PROGRAMS.1),
                args.map(|arg| (*arg).to_owned()).collect(),
                Language::Juggler,
            )
        }
    };
    let spec = SpawnSpec {
        program,
        args: args.into_iter().map(Into::into).collect(),
        env: environment_without(|name| name.starts_with("MOZ_") || name.starts_with("PW_")),
    };
    let (child, channel) = spawn_with_channel(spec).await.unwrap();
    let driver = Driver::connect(channel, language, phone, [7; 32], PATIENCE);
    let driver = driver.await.unwrap();
    println!("{engine:?} speaks after {:?}", since.elapsed());
    (child, driver, data)
}

async fn answers(engine: Engine) {
    let (child, driver, _data) = started(engine, None).await;
    let page = driver.open().await.unwrap();
    page.go_nowhere().await.unwrap();
    let answer = page.evaluate(SCRIPT, PATIENCE).await.unwrap();
    println!("{answer}");
    let window = answer["window"].as_str().unwrap();
    assert!(window.starts_with("Mozilla/5.0"));
    assert_eq!(
        (&answer["frame"], &answer["worker"]),
        (&answer["window"], &answer["window"])
    );
    assert_eq!(answer["secure"], true);
    let _ = driver.close().await;
    let ended = tokio::time::timeout(Duration::from_secs(20), child.process.exited());
    assert!(ended.await.is_ok(), "it does not close");
    let gone = tokio::time::timeout(Duration::from_secs(5), driver.gone());
    assert!(gone.await.is_ok(), "its channel is still there");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_answers() {
    answers(Engine::AliasMode).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_answers() {
    answers(Engine::Camoucat).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn aliasmode_works_like_a_person() {
    let (_child, driver, _data) = started(Engine::AliasMode, None).await;
    works_like_a_person(&driver).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn camoucat_works_like_a_person() {
    let (_child, driver, _data) = started(Engine::Camoucat, None).await;
    works_like_a_person(&driver).await;
}

/// Frames of other sites and workers have processes and names of their own.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn an_iphone_is_one_in_every_corner() {
    let agent = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 \
                 (KHTML, like Gecko) Version/26.2 Mobile/15E148 Safari/604.1";
    let phone = PhoneView {
        page: ScreenSize {
            width: 393,
            height: 720,
        },
        screen: ScreenSize {
            width: 393,
            height: 852,
        },
        density: 30_000,
        zoom: 100,
        iphone: Some(agent.to_owned()),
    };
    let (_child, driver, _data) = started(Engine::AliasMode, Some(phone)).await;
    let page = driver.open().await.unwrap();
    let address = site().await.replace("127.0.0.1", "localhost");
    page.go(&format!("{address}/corners"), Stage::Loaded, PATIENCE)
        .await
        .unwrap();
    let told = r"new Promise(done => {
        const look = () => {
          const { told } = document.documentElement.dataset;
          told ? done(JSON.parse(told)) : setTimeout(look, 50);
        };
        look();
    })";
    let told = page.evaluate(told, PATIENCE).await.unwrap();
    let ours = page.evaluate("'userAgentData' in navigator", PATIENCE);
    assert_eq!(
        ours.await.unwrap(),
        false,
        "we see another browser than pages"
    );
    println!("{told:#}");
    let corners = told.as_object().unwrap();
    assert_eq!(corners.len(), 6);
    for (corner, told) in corners {
        assert_eq!(told["agent"], agent, "{corner}");
        assert_eq!(told["platform"], "iPhone", "{corner}");
        assert_eq!(told["chrome"], serde_json::json!([]), "{corner}");
        // Without a graphics card a browser has no WebGL.
        let card = serde_json::json!(["Apple Inc.", "Apple GPU"]);
        let has_none = std::env::var_os("HIDDENPOOL_NO_CARD").is_some() && told["card"].is_null();
        assert!(
            has_none || told["card"] == card,
            "{corner}: {}",
            told["card"]
        );
        let headers = told["headers"].as_str().unwrap().to_lowercase();
        assert!(!headers.contains("sec-ch-ua"), "{corner}: {headers}");
        assert!(headers.contains("iphone"), "{corner}: {headers}");
    }
    for corner in ["page", "frame"] {
        assert_eq!(told[corner]["vendor"], "Apple Computer, Inc.", "{corner}");
    }
    // A finger of ours is as wide as the one the browser makes of the mouse of a person.
    let hears = "void addEventListener('pointerdown', (e) => { document.title = \
                 `${e.pointerType} ${e.width} ${e.pressure}`; })";
    page.evaluate(hears, PATIENCE).await.unwrap();
    // Below the frame.
    let at = Target::Point(Point { x: 200., y: 600. });
    page.click(&at, &Click::default()).await.unwrap();
    assert_eq!(page.about().await.title, "touch 23 1");
    // The browser needs for its own pages and for extensions what sites must not see.
    page.go("chrome://version", Stage::Loaded, PATIENCE)
        .await
        .unwrap();
    let ours = page.evaluate("typeof chrome", PATIENCE);
    assert_eq!(ours.await.unwrap(), "object");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a real browser"]
async fn a_tab_that_has_crashed_comes_back() {
    let (_child, driver, _data) = started(Engine::AliasMode, None).await;
    let old = driver.open().await.unwrap();
    let _ = old.set_out("chrome://crash").await;
    let gone = async {
        while driver.tab(old.id()).is_some() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(PATIENCE, gone).await.unwrap();
    // The person loads it again.
    old.set_out(&site().await).await.unwrap();
    let back = async {
        loop {
            let last = driver.tabs().pop();
            if let Some(tab) = last.filter(|tab| tab.id() > old.id()) {
                return tab;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let new = tokio::time::timeout(PATIENCE, back).await.unwrap();
    let shop = Condition::Text("Log in".to_owned());
    new.wait(&shop, PATIENCE).await.unwrap();
}
