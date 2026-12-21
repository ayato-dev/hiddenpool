#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::time::Duration;

use common::{run_hiddenpool, start_hiddenpool, start_hiddenpool_background};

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

#[test]
fn the_interface_runs_and_its_settings_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let dir_text = dir.path().to_str().unwrap();
    // With a window this time; it stays hidden.
    let mut app = start_hiddenpool(dir.path(), &[]);
    let set = run_hiddenpool(&[
        "--data-dir",
        dir_text,
        "cli",
        "settings_general_set",
        "--json",
        r#"{"file":{"ui":{"theme":"dark","language":"en"}}}"#,
    ]);
    assert_eq!(set.code, 0, "{set:?}");
    let quit = run_hiddenpool(&["--data-dir", dir_text, "cli", "app_quit", "--wait"]);
    assert_eq!(quit.code, 0, "{quit:?}");
    assert_eq!(app.wait_exit(Duration::from_secs(15)), 0);
    let file = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(file.contains(r#"theme = "dark""#), "{file}");

    let mut app = start_hiddenpool(dir.path(), &[]);
    let read = run_hiddenpool(&["--data-dir", dir_text, "cli", "settings_general_get"]);
    assert!(read.stdout.contains(r#""language":"en""#), "{read:?}");
    run_hiddenpool(&["--data-dir", dir_text, "cli", "app_quit", "--wait"]);
    assert_eq!(app.wait_exit(Duration::from_secs(15)), 0);
}
