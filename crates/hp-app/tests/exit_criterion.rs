#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::time::Duration;

use common::{run_hiddenpool, start_hiddenpool_background};

#[test]
fn setting_survives_app_restart() {
    let dir = tempfile::tempdir().unwrap();
    let dir_text = dir.path().to_str().unwrap();
    let mut app = start_hiddenpool_background(dir.path());
    assert_eq!(
        run_hiddenpool(&[
            "--data-dir",
            dir_text,
            "cli",
            "settings_general_set",
            "--json",
            r#"{"db":{"backup.daily":false}}"#
        ])
        .code,
        0
    );
    assert_eq!(
        run_hiddenpool(&["--data-dir", dir_text, "cli", "app_quit", "--wait"]).code,
        0
    );
    assert_eq!(app.wait_exit(Duration::from_secs(15)), 0);
    drop(app);
    // 08 §2.2: after a normal exit only the database file remains.
    assert!(dir.path().join("hiddenpool.db").exists());
    assert!(!dir.path().join("hiddenpool.db-wal").exists());
    assert!(!dir.path().join("hiddenpool.db-shm").exists());

    let app = start_hiddenpool_background(dir.path());
    let out = run_hiddenpool(&["--data-dir", dir_text, "cli", "settings_general_get"]);
    assert!(out.stdout.contains(r#""backup.daily":false"#), "{out:?}");
    drop(app);
}
