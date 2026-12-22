//! A browser for the tests of sessions. It reads the arguments of `AliasMode` and behaves as
//! the name of its profile says. With `net-worker` it is a network process, as the program
//! itself is, with `run` it is Xray, and with `--defaults-torrc` Tor.
#![allow(clippy::print_stderr, clippy::exit, reason = "a program for tests")]

use std::fs::OpenOptions;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::PathBuf;
use std::time::Duration;

use hp_platform::test_support::{own_channel, show_until_closed};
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
        // A test carries the computer away with a file.
        let sign = init.folder.join("moves");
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

/// What a page would see of a browser with these arguments.
fn seen(args: &[String], lies: bool) -> Value {
    let value = |name: &str| {
        let name = format!("--fingerprint-{name}=");
        args.iter().find_map(|arg| arg.strip_prefix(&name))
    };
    let number = |name: &str| value(name).and_then(|value| value.parse::<u16>().ok());
    let languages: Vec<_> = value("locale").unwrap_or("en").split(',').collect();
    let page = json!({
        "agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/159.0.0.0 Safari/537.36",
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

/// Speaks as much of CDP as a check of a fingerprint needs.
fn listen(seen: &Value) -> Option<()> {
    let (commands, mut answers) = own_channel()?;
    let mut say = |mut message: Value| {
        message["sessionId"] = json!("session");
        let mut bytes = message.to_string().into_bytes();
        bytes.push(0);
        answers.write_all(&bytes).ok()
    };
    for command in BufReader::new(commands).split(0) {
        let command: Value = serde_json::from_slice(&command.ok()?).ok()?;
        let result = match command["method"].as_str()? {
            "Target.createTarget" => json!({ "targetId": "page" }),
            "Target.attachToTarget" => json!({ "sessionId": "session" }),
            "Page.navigate" => {
                say(json!({ "method": "Fetch.requestPaused", "params": { "requestId": "1" } }))?;
                json!({ "frameId": "frame" })
            }
            "Fetch.fulfillRequest" => {
                say(json!({ "method": "Page.loadEventFired", "params": {} }))?;
                json!({})
            }
            "Page.createIsolatedWorld" => json!({ "executionContextId": 1 }),
            "Runtime.evaluate" => json!({ "result": { "value": seen } }),
            _ => json!({}),
        };
        say(json!({ "id": command["id"], "result": result }))?;
        if command["method"] == "Browser.close" {
            return Some(());
        }
    }
    None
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().find_map(|arg| arg.strip_prefix(name));
    let data = PathBuf::from(value("--user-data-dir=").unwrap_or_default());
    let label = value("--aliasmode-window-label=").unwrap_or_default();
    let _ = std::fs::write(data.join("args.txt"), args.join("\n"));
    // As Chromium does: nobody else opens it while the browser runs.
    let _lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .share_mode(0)
        .open(data.join("lockfile"));
    let is = |name: &str| label.starts_with(name);
    if is("Refuses") {
        eprintln!("[1:2:ERROR] apostate: the seed is not to my taste");
        std::process::exit(1);
    }
    if is("Vanishes") {
        return;
    }
    if args.iter().any(|arg| arg == "--remote-debugging-pipe") {
        if listen(&seen(&args, is("Lies"))).is_none() {
            std::process::exit(3);
        }
        return;
    }
    if is("Slow") {
        std::thread::sleep(MOMENT * 3);
    }
    if is("Crashes") {
        exit_after(MOMENT, 0xC000_0005);
    }
    if is("Leaves") {
        exit_after(MOMENT, 0);
    }
    if show_until_closed(is("Stubborn")).is_err() {
        std::process::exit(2);
    }
}
