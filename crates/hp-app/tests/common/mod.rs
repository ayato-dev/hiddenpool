#![cfg(windows)]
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
/// No modal message boxes while a test runs.
const ENV: &[(&str, &str)] = &[("HIDDENPOOL_NO_MSGBOX", "1")];

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_hiddenpool"))
}

pub fn run_hiddenpool(args: &[&str]) -> RunOutput {
    test_support::run(&exe(), args, ENV, RUN_TIMEOUT).unwrap()
}

/// A running application on a data folder; killed when dropped.
pub struct App {
    process: Spawned,
    dir: PathBuf,
}

pub fn start_hiddenpool_background(dir: &Path) -> App {
    let dir_text = dir.to_str().unwrap();
    let process =
        test_support::spawn(&exe(), &["--data-dir", dir_text, "--background"], ENV).unwrap();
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
