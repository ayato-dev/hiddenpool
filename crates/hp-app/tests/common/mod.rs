#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions; each test file uses a different subset"
)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hp_platform::test_support::{self, RunOutput, Spawned};

const RUN_TIMEOUT: Duration = Duration::from_secs(60);
const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// Nothing on the screen while a test runs: no message boxes, no window, no tray icon.
const ENV: &[(&str, &str)] = &[("HIDDENPOOL_HEADLESS", "1")];

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_hiddenpool"))
}

pub fn run_hiddenpool(args: &[&str]) -> RunOutput {
    test_support::run(&exe(), args, ENV, RUN_TIMEOUT).unwrap()
}

/// The program for terminals.
pub fn run_console(args: &[&str]) -> RunOutput {
    let console = Path::new(env!("CARGO_BIN_EXE_hiddenpool-console"));
    test_support::run(console, args, ENV, RUN_TIMEOUT).unwrap()
}

/// A running application on a data folder; killed when dropped.
pub struct App {
    process: Spawned,
    dir: PathBuf,
}

pub fn start_hiddenpool_background(dir: &Path) -> App {
    start_hiddenpool(dir, &["--background"])
}

/// Starts the program and waits until it answers.
pub fn start_hiddenpool(dir: &Path, args: &[&str]) -> App {
    let dir_text = dir.to_str().unwrap();
    let args = [&["--data-dir", dir_text], args].concat();
    let process = test_support::spawn(&exe(), &args, ENV).unwrap();
    let mut app = App {
        process,
        dir: dir.to_path_buf(),
    };
    let started = Instant::now();
    loop {
        let status = run_hiddenpool(&["--data-dir", dir_text, "cli", "system_status"]);
        if status.code == 0 {
            return app;
        }
        assert!(
            app.process.is_running(),
            "the application exited while starting: {status:?}"
        );
        assert!(
            started.elapsed() < READY_TIMEOUT,
            "the application did not become ready: {status:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl App {
    pub fn data_dir(&self) -> &str {
        self.dir.to_str().unwrap()
    }

    /// Panics if the application is still running after `timeout`.
    pub fn wait_exit(&mut self, timeout: Duration) -> i32 {
        let status = self.process.wait_exit(timeout).unwrap();
        status
            .unwrap_or_else(|| panic!("the application did not exit"))
            .code()
            .unwrap_or(-1)
    }

    /// Windows shuts down.
    #[cfg(windows)]
    pub fn end_session(&self) {
        self.process.end_session();
    }

    pub fn log_text(&self) -> String {
        log_text(&self.dir)
    }

    /// Waits for `count` activation lines in the log; the writer is asynchronous.
    pub fn wait_activations(&self, count: usize) -> usize {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let seen = self.log_text().matches("activation requested").count();
            if seen >= count || Instant::now() >= deadline {
                return seen;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

pub fn log_text(dir: &Path) -> String {
    let Ok(entries) = std::fs::read_dir(dir.join("logs")) else {
        return String::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("app."))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .collect()
}

/// Whether `output` holds the text under `key`, whatever language the computer speaks.
pub fn says(output: &str, key: &str) -> bool {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/locales");
    let languages = rust_i18n_support::load_locales(folder, |_| false);
    languages.values().any(|texts| {
        // The words around the values that were filled in.
        let for_a_mac = texts.get(&format!("on_mac.{key}"));
        let text = for_a_mac.filter(|_| cfg!(target_os = "macos"));
        text.unwrap_or(&texts[key])
            .split("%{")
            .enumerate()
            .map(|(ix, part)| match part.split_once('}') {
                Some((_, words)) if ix > 0 => words,
                _ => part,
            })
            .all(|words| output.contains(words))
    })
}
