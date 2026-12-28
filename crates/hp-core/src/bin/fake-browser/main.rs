//! A browser for the tests of sessions. It reads the arguments of `AliasMode` and behaves as
//! the name of its profile says. With `net-worker` it is a network process, as the program
//! itself is, with `run` it is Xray, and with `--defaults-torrc` Tor.
#![allow(
    clippy::print_stderr,
    clippy::exit,
    clippy::disallowed_methods,
    reason = "a program for tests"
)]

mod pages;

use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::time::Duration;

use hp_platform::test_support::show_until_closed;
use serde_json::{Value, json};

/// Nothing of a failed test stays on the computer longer than this.
const LIFE: Duration = Duration::from_secs(60);
/// A network process nobody needs any more keeps this file from being built again.
const PATIENCE: Duration = Duration::from_secs(3);
const MOMENT: Duration = Duration::from_millis(600);

fn exit_after(pause: Duration, code: u32) {
    std::thread::spawn(move || {
        std::thread::sleep(pause);
        std::process::exit(code.cast_signed());
    });
}

fn net_worker() {
    let runtime = tokio::runtime::Runtime::new();
    if let (Ok(runtime), Ok(init)) = (runtime, hp_net::worker::read_init(std::io::stdin())) {
        // A test holds the way up with a file.
        while init.folder.join("stuck").exists() {
            std::thread::sleep(PATIENCE / 100);
        }
        // Another one carries the computer away.
        let sign = init.folder.join("moves");
        hp_net::world::read_names_in(init.folder.join("atlas"));
        std::thread::spawn(move || {
            loop {
                if std::fs::remove_file(&sign).is_ok() {
                    hp_net::world::carry_away();
                }
                std::thread::sleep(PATIENCE / 100);
            }
        });
        let exit = runtime.block_on(hp_net::worker::run_with(
            init,
            hp_net::world::movable,
            hp_net::world::Outside::probes(),
            PATIENCE,
        ));
        std::process::exit(exit as i32);
    }
}

/// As Chromium does it: nobody else opens this file while the browser runs.
#[cfg(windows)]
fn hold(data: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .share_mode(0)
        .open(data.join("lockfile"))
}

/// As Chromium does it on a Mac: a link that tells who works here.
#[cfg(target_os = "macos")]
fn hold(data: &Path) -> std::io::Result<()> {
    let link = data.join("SingletonLock");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(format!("mac.local-{}", std::process::id()), link)
}

/// As Chromium does it: a start that does not go on with the last tabs begins with an empty one,
/// and that is what the next start goes on with.
fn open_tabs(data: &Path, args: &[String]) -> std::io::Result<()> {
    let sessions = data.join("Default").join("Sessions");
    if args.iter().any(|arg| arg == "--restore-last-session") {
        return Ok(());
    }
    let _ = std::fs::remove_dir_all(&sessions);
    std::fs::create_dir_all(&sessions)?;
    std::fs::write(sessions.join("Session_1"), "one empty tab")
}

/// As the helpers of Chromium do it: this one writes a moment after its browser has ended.
fn help(data: &Path) {
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
    std::thread::sleep(MOMENT);
    let _ = std::fs::write(data.join("late.txt"), "");
}

/// The helper hears of the end of this program when the input goes away.
fn start_helper(data: &Path) -> std::io::Result<Option<ChildStdin>> {
    let mut helper = Command::new(std::env::current_exe()?);
    let helper = helper.arg("helper").arg(data).stdin(Stdio::piped());
    Ok(helper.spawn()?.stdin)
}

/// As Chromium does it: it says so at its end, and the new one has the same arguments. On a Mac that
/// is of nobody's family.
fn begin_anew(data: &Path, args: &[String]) -> std::io::Result<()> {
    let state = json!({ "was": { "restarted": true } });
    std::fs::write(data.join("Local State"), state.to_string())?;
    let mut new = Command::new(std::env::current_exe()?);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut new, 0);
    let new = new.arg("anew").args(args).spawn()?;
    std::fs::write(data.join("anew.txt"), new.id().to_string())
}

/// Another program with a document the person has downloaded and opened from the browser.
fn open_document(data: &Path) -> std::io::Result<()> {
    let downloads = data.with_file_name("downloads");
    std::fs::create_dir_all(&downloads)?;
    let letter = downloads.join("letter.txt");
    std::fs::write(&letter, "Dear Alice")?;
    let browser = std::env::current_exe()?;
    // Beside the folders of the browsers and of the profiles.
    let reader = browser.ancestors().nth(4).unwrap_or(&browser);
    let reader = reader.join("reader.exe");
    std::fs::copy(&browser, &reader)?;
    let reader = Command::new(reader).arg("reader").arg(letter).spawn()?;
    std::fs::write(data.join("reader.txt"), reader.id().to_string())
}

/// Holds the document as long as its window is open.
fn read_document() {
    let _letter = std::env::args_os().nth(2).map(std::fs::File::open);
    let _ = show_until_closed(false);
}

/// What a page would see of a browser with these arguments.
fn seen(args: &[String], lies: bool) -> Value {
    let value = |name: &str| {
        let name = format!("--fingerprint-{name}=");
        args.iter().find_map(|arg| arg.strip_prefix(&name))
    };
    let number = |name: &str| value(name).and_then(|value| value.parse::<u16>().ok());
    let languages: Vec<_> = value("locale").unwrap_or("en").split(',').collect();
    let page = json!({
        "agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
                  Chrome/159.0.0.0 Safari/537.36",
        "platform": "Win32",
        "cores": number("hardware-concurrency").unwrap_or(8),
        "memory": number("device-memory").unwrap_or(8),
        "languages": languages,
        "zone": value("timezone").filter(|_| !lies).unwrap_or("Asia/Tokyo"),
    });
    json!({
        "page": page, "frame": page, "worker": page,
        "screen": [number("screen-width"), number("screen-height")],
        "driven": false, "calls": [], "location": "denied",
    })
}

fn main() {
    let role = std::env::args().nth(1);
    if role.as_deref() == Some("net-worker") {
        return net_worker();
    }
    exit_after(LIFE, 9);
    if role.as_deref() == Some("run") {
        return hp_net::world::pretend_xray();
    }
    if role.as_deref() == Some("--defaults-torrc") {
        return hp_net::world::pretend_tor();
    }
    if role.as_deref() == Some("helper") {
        return help(&PathBuf::from(
            std::env::args_os().nth(2).unwrap_or_default(),
        ));
    }
    if role.as_deref() == Some("reader") {
        return read_document();
    }
    let is_new = role.as_deref() == Some("anew");
    if is_new {
        std::thread::sleep(MOMENT);
    }
    let args: Vec<String> = std::env::args().skip(1 + usize::from(is_new)).collect();
    let value = |name: &str| args.iter().find_map(|arg| arg.strip_prefix(name));
    let data = PathBuf::from(value("--user-data-dir=").unwrap_or_default());
    let label = value("--aliasmode-window-label=").unwrap_or_default();
    let _lock = hold(&data);
    let _ = open_tabs(&data, &args);
    let _ = std::fs::write(data.join("args.txt"), args.join("\n"));
    let is = |name: &str| label.starts_with(name);
    if is("Refuses") {
        eprintln!("[1:2:ERROR] apostate: the seed is not to my taste");
        std::process::exit(1);
    }
    if is("Vanishes") {
        return;
    }
    if args.iter().any(|arg| arg == "--remote-debugging-pipe") && !is("Deaf") {
        let seen = seen(&args, is("Lies"));
        let data = data.clone();
        let speak = move || {
            let code = pages::listen(&seen, &data).map_or(3, |()| 0);
            std::process::exit(code);
        };
        // A check of a fingerprint has no window anybody could see.
        if args
            .iter()
            .any(|arg| arg == "--window-position=-32000,-32000")
        {
            speak();
        }
        std::thread::spawn(speak);
    }
    let _helper = is("Helped").then(|| start_helper(&data));
    if is("Reads") {
        let _ = open_document(&data);
    }
    if is("Slow") {
        std::thread::sleep(MOMENT * 3);
    }
    // Long enough to be seen on a busy computer.
    if is("Crashes") {
        exit_after(MOMENT * 4, 0xC000_0005);
    }
    let goes_on = args.iter().any(|arg| arg == "--restore-last-session");
    if is("Relaunches") && !is_new && !goes_on {
        let (data, args) = (data.clone(), args.clone());
        std::thread::spawn(move || {
            std::thread::sleep(MOMENT * 4);
            std::process::exit(begin_anew(&data, &args).map_or(4, |()| 0));
        });
    }
    if is("Leaves") {
        exit_after(MOMENT * 4, 0);
    }
    #[cfg(target_os = "macos")]
    if is("Stays") {
        let _ = hp_platform::test_support::show_until_asked_twice();
        return;
    }
    if show_until_closed(is("Stubborn")).is_err() {
        std::process::exit(2);
    }
    if is("Returns") && !is_new {
        let _ = begin_anew(&data, &args);
    }
}
