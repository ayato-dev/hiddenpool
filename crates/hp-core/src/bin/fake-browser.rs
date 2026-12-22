//! A browser for the tests of sessions. It reads the arguments of `AliasMode` and behaves as
//! the name of its profile says. With `net-worker` it is a network process, as the program
//! itself is, with `run` it is Xray, and with `--defaults-torrc` Tor.
#![allow(clippy::print_stderr, clippy::exit, reason = "a program for tests")]

use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::PathBuf;
use std::time::Duration;

use hp_platform::test_support::show_until_closed;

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
        let exit = runtime.block_on(hp_net::worker::run_with(
            init,
            hp_net::world::Outside::probes(),
            PATIENCE,
        ));
        std::process::exit(exit as i32);
    }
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
