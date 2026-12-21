//! The program for terminals (01 §7.8): what `hiddenpool cli` prints can be redirected.
#![cfg(windows)]

mod common;

use common::{run_console, start_hiddenpool_background};

#[test]
fn the_terminal_program_talks_to_the_running_one() {
    let dir = tempfile::tempdir().unwrap();
    let dir_text = dir.path().to_str().unwrap();
    let silent = run_console(&["--data-dir", dir_text, "cli", "system_status"]);
    assert_eq!(silent.code, 3, "{silent:?}");
    assert!(
        silent.stderr.contains("HiddenPool не запущен"),
        "{silent:?}"
    );

    let app = start_hiddenpool_background(dir.path());
    let list = run_console(&["--data-dir", dir_text, "cli", "--list"]);
    assert_eq!(list.code, 0, "{list:?}");
    assert!(list.stdout.contains("system_report"), "{list:?}");
    drop(app);
}

#[test]
fn wrong_arguments_exit_with_2() {
    assert_eq!(run_console(&["cli"]).code, 2);
    assert_eq!(run_console(&["--no-such-flag"]).code, 2);
}
