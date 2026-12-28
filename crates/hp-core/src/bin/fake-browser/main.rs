//! A browser for the tests of sessions. It reads the arguments of `AliasMode` and behaves as
//! the name of its profile says. With `net-worker` it is a network process and with `memfs` one that
//! keeps files, as the program itself is, with `run` it is Xray, and with `--defaults-torrc` Tor.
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

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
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
            std::sync::Arc::new(hp_net::world::movable),
            hp_net::world::Outside::services(),
            PATIENCE,
        ));
        std::process::exit(exit as i32);
    }
}

/// Keeps the files of a folder in memory, as the program itself does. When a test wants that, whoever
/// needs more of it than a little waits for ever.
#[cfg(windows)]
fn keep_files(folder: &Path) -> Result<(), hp_platform::PlatformError> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use hp_memfs::{Disk, Memory, PIECE};
    use hp_platform::memory::KIND;
    use hp_platform::volume::{Security, Space, mount};

    let data = folder.ancestors().nth(2).unwrap_or(folder);
    if !data.join("stuck").exists() {
        return hp_memfs::keep(folder, PATIENCE);
    }
    let is_given = AtomicBool::new(false);
    let source = move || {
        while is_given.swap(true, Ordering::Relaxed) {
            std::thread::park();
        }
        Some(Box::new(vec![0_u8; PIECE]) as Memory)
    };
    let security = Security::of_this_person()?;
    let disk = Arc::new(Disk::new(usize::MAX, source, security, Space::default));
    let mounted = mount(folder, KIND, std::process::id(), Arc::clone(&disk))?;
    disk.until_left(PATIENCE);
    drop(mounted);
    Ok(())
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

/// The machine `AliasMode` is told.
fn machine(coded: Option<&str>) -> Value {
    let machine = coded.and_then(|coded| STANDARD.decode(coded).ok());
    let machine = machine.and_then(|machine| serde_json::from_slice(&machine).ok());
    machine.unwrap_or_default()
}

/// What a page would see of a browser with this machine and this data.
fn seen(machine: &Value, data: &Path, lies: bool) -> Value {
    let settings = std::fs::read(data.join("Default").join("Preferences")).unwrap_or_default();
    let settings: Value = serde_json::from_slice(&settings).unwrap_or_default();
    let may_ask = settings["profile"]["default_content_setting_values"]["geolocation"] == 3;
    let locale = &machine["locale"];
    let languages = locale["accept_languages"].as_str().unwrap_or("en");
    let languages: Vec<_> = languages.split(',').collect();
    let zone = locale["timezone"].as_str().filter(|_| !lies);
    let memory = machine["memory"]["total_bytes"].as_u64();
    let page = json!({
        "agent": machine["browser"]["user_agent"],
        "platform": machine["platform"]["navigator_platform"],
        "cores": machine["cpu"]["logical_cores"].as_u64().unwrap_or(8),
        "memory": memory.map_or(8, |bytes| bytes >> 30),
        "languages": languages,
        "zone": zone.unwrap_or("Asia/Tokyo"),
        "locale": languages[0],
    });
    let screen = &machine["screen"];
    json!({
        "page": page, "frame": page, "worker": page,
        "screen": [screen["width"], screen["height"]],
        "free": screen["avail_height"],
        "density": screen["device_pixel_ratio"].as_f64().unwrap_or(1.),
        "version": machine["platform"]["version"],
        "battery": machine["battery"]["level"].as_f64().unwrap_or(1.),
        "driven": false, "calls": [], "location": if may_ask { "prompt" } else { "denied" },
    })
}

fn main() {
    let role = std::env::args().nth(1);
    if role.as_deref() == Some("net-worker") {
        return net_worker();
    }
    // A real browser may have it open for longer than any made-up one lives.
    #[cfg(windows)]
    if role.as_deref() == Some("memfs") {
        let folder = std::env::args_os().nth(3).unwrap_or_default();
        if let Err(error) = keep_files(Path::new(&folder)) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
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
    let machine = machine(value("--apostate-profile="));
    let told = format!("{}\n{machine}", args.join("\n"));
    let _ = std::fs::write(data.join("args.txt"), told);
    let is = |name: &str| label.starts_with(name);
    if is("Refuses") {
        eprintln!("[1:2:ERROR] apostate: the seed is not to my taste");
        std::process::exit(1);
    }
    if is("Vanishes") {
        return;
    }
    if args.iter().any(|arg| arg == "--remote-debugging-pipe") && !is("Deaf") {
        let seen = seen(&machine, &data, is("Lies"));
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
    if is("Hoards") {
        let data = data.clone();
        std::thread::spawn(move || {
            let _ = std::fs::write(data.join("begins"), "");
            let _ = std::fs::write(data.join("hoard"), vec![1; 1 << 21]);
        });
    }
    // Long enough to be seen on a busy computer.
    if is("Crashes") {
        exit_after(MOMENT * 4, 0xC000_0005);
    }
    if is("Relaunches") {
        let (data, args) = (data.clone(), args.clone());
        // A test presses the button with a file.
        std::thread::spawn(move || {
            while std::fs::remove_file(data.join("relaunch")).is_err() {
                std::thread::sleep(PATIENCE / 100);
            }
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
