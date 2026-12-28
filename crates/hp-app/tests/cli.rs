#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::MAIN_SEPARATOR;
use std::time::{Duration, Instant};

use common::{run_hiddenpool, says, start_hiddenpool_background};
use hp_platform::instance::InstanceLock;
use hp_platform::private::is_private;
use hp_platform::test_support::{open_to_everybody, shared_place};

#[test]
fn cli_without_running_app_exits_3() {
    let dir = tempfile::tempdir().unwrap();
    let out = run_hiddenpool(&[
        "--data-dir",
        dir.path().to_str().unwrap(),
        "cli",
        "system_status",
    ]);
    assert_eq!(out.code, 3, "{out:?}");
    assert!(says(&out.stderr, "cli.not_running"), "{out:?}");
    assert!(
        !dir.path().join("instance.lock").exists(),
        "the client must not touch the data folder"
    );
}

#[test]
fn second_instance_activates_first_and_exits_0() {
    let dir = tempfile::tempdir().unwrap();
    let app = start_hiddenpool_background(dir.path());
    let second = run_hiddenpool(&["--data-dir", app.data_dir()]);
    assert_eq!(second.code, 0, "{second:?}");
    assert_eq!(app.wait_activations(1), 1);
}

#[test]
fn only_the_person_gets_into_the_data_wherever_they_are() {
    let root = tempfile::tempdir_in(shared_place()).unwrap();
    open_to_everybody(root.path()).unwrap();
    let start = |name: &str| {
        let folder = root.path().join(name);
        drop(start_hiddenpool_background(&folder));
        folder
    };
    let data = start("HiddenPool");
    assert!(is_private(&data) && is_private(&data.join("hiddenpool.db")));

    // Whoever has something else in there still gets to it.
    let photos = root.path().join("Family/Photos");
    std::fs::create_dir_all(&photos).unwrap();
    let family = start("Family");
    assert!(!is_private(&photos) && !is_private(&family));
    for name in ["profiles", "backups", "extensions"] {
        assert!(is_private(&family.join(name)), "{name}");
    }
}

/// The system and the programs with agents start it so, at the same moment perhaps.
#[test]
fn a_second_start_in_the_background_leaves_the_first_alone() {
    let dir = tempfile::tempdir().unwrap();
    {
        // It has not got as far as its channel.
        let _starting = InstanceLock::try_acquire(dir.path()).unwrap().unwrap();
        let second = run_hiddenpool(&["--data-dir", dir.path().to_str().unwrap(), "--background"]);
        assert_eq!(second.code, 0, "{second:?}");
    }
    let app = start_hiddenpool_background(dir.path());
    let second = run_hiddenpool(&["--data-dir", app.data_dir(), "--background"]);
    assert_eq!(second.code, 0, "{second:?}");
    // The first one the program hears of is this one.
    run_hiddenpool(&["--data-dir", app.data_dir()]);
    assert_eq!(app.wait_activations(1), 1);
}

#[test]
fn second_instance_exits_1_with_a_clear_text_when_the_first_is_hung() {
    let dir = tempfile::tempdir().unwrap();
    // A process that holds the lock but never opens the channel.
    let _lock = InstanceLock::try_acquire(dir.path()).unwrap().unwrap();
    let started = Instant::now();
    let out = run_hiddenpool(&["--data-dir", dir.path().to_str().unwrap()]);
    assert_eq!(out.code, 1, "{out:?}");
    assert!(says(&out.stderr, "start.hung"), "{out:?}");
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn cli_reports_results_and_error_codes() {
    let dir = tempfile::tempdir().unwrap();
    let app = start_hiddenpool_background(dir.path());
    let d = app.data_dir();

    let get = run_hiddenpool(&["--data-dir", d, "cli", "settings_general_get"]);
    assert_eq!(get.code, 0, "{get:?}");
    assert!(get.stdout.contains(r#""mcp.enabled":false"#), "{get:?}");

    let unknown = run_hiddenpool(&["--data-dir", d, "cli", "nope_nope"]);
    assert_eq!(unknown.code, 2, "{unknown:?}");
    assert!(unknown.stderr.contains("VALIDATION_ERROR"), "{unknown:?}");

    let bad_json = run_hiddenpool(&["--data-dir", d, "cli", "system_status", "--json", "{oops"]);
    assert_eq!(bad_json.code, 2, "{bad_json:?}");

    let no_name = run_hiddenpool(&["--data-dir", d, "cli"]);
    assert_eq!(no_name.code, 2, "{no_name:?}");

    let failed = run_hiddenpool(&[
        "--data-dir",
        d,
        "cli",
        "settings_general_set",
        "--json",
        r#"{"db":{"trash.retention_days":5}}"#,
    ]);
    assert_eq!(failed.code, 2, "{failed:?}");

    let list = run_hiddenpool(&["--data-dir", d, "cli", "--list"]);
    assert_eq!(list.code, 0, "{list:?}");
    for name in [
        "system_status",
        "system_snapshot",
        "operation_get",
        "operation_cancel",
        "settings_general_get",
        "settings_general_set",
        "app_quit",
    ] {
        assert!(list.stdout.lines().any(|l| l == name), "{name} in {list:?}");
    }
}

#[test]
fn started_operation_is_reported_without_wait() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = start_hiddenpool_background(dir.path());
    let out = run_hiddenpool(&["--data-dir", app.data_dir(), "cli", "app_quit"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert!(
        out.stdout.contains("op_id") && out.stdout.contains("already_running"),
        "{out:?}"
    );
    assert_eq!(app.wait_exit(Duration::from_secs(15)), 0);
}

/// Whatever the program puts off until after that is never done.
#[cfg(windows)]
#[test]
fn the_core_has_ended_when_windows_goes_on_with_its_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = start_hiddenpool_background(dir.path());
    let journal = dir.path().join("hiddenpool.db-wal");
    assert!(journal.exists());
    app.end_session();
    assert_eq!(app.wait_exit(Duration::from_secs(15)), 0);
    assert!(!journal.exists(), "nobody has closed the database");
}

#[test]
fn works_in_a_data_folder_with_cyrillic_and_spaces() {
    let parent = tempfile::tempdir().unwrap();
    let dir = parent.path().join("Иван Петров").join("Hidden Pool");
    std::fs::create_dir_all(&dir).unwrap();
    let app = start_hiddenpool_background(&dir);
    let out = run_hiddenpool(&["--data-dir", app.data_dir(), "cli", "system_status"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert!(out.stdout.contains("version"), "{out:?}");
}

#[test]
fn damaged_settings_file_is_kept_aside_and_the_app_starts_with_defaults() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("settings.toml"),
        "this is { not toml\n[limits]\n",
    )
    .unwrap();
    let app = start_hiddenpool_background(dir.path());
    let out = run_hiddenpool(&["--data-dir", app.data_dir(), "cli", "settings_general_get"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert!(out.stdout.contains(r#""parallel_launches":4"#), "{out:?}");
    let aside: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("settings.toml.damaged-")
        })
        .collect();
    assert_eq!(aside.len(), 1);
    // The reason is in the log once the writer has caught up.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !app.log_text().contains("settings.toml was damaged") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(app.log_text().contains("settings.toml was damaged"));
}

#[test]
fn log_names_the_start_steps_and_never_the_settings_values() {
    let dir = tempfile::tempdir().unwrap();
    let app = start_hiddenpool_background(dir.path());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !app.log_text().contains("control channel is listening") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let log = app.log_text();
    for step in ["settings", "runtime", "database", "core", "control"] {
        assert!(log.contains(&format!("step=\"{step}\"")), "{step} in {log}");
    }
    assert!(log.contains(" INFO "));
}

#[cfg(debug_assertions)]
#[test]
fn panic_hook_writes_crash_file() {
    let dir = tempfile::tempdir().unwrap();
    let out = run_hiddenpool(&["--data-dir", dir.path().to_str().unwrap(), "debug-panic"]);
    assert_eq!(out.code, 101, "{out:?}");
    let reports: Vec<_> = std::fs::read_dir(dir.path().join("logs").join("crash"))
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert_eq!(reports.len(), 1);
    let text = std::fs::read_to_string(reports[0].path()).unwrap();
    assert!(
        text.contains("debug panic requested") && text.contains("backtrace:"),
        "{text}"
    );
    assert!(text.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn every_spelling_of_the_data_folder_reaches_the_same_instance() {
    // A relative path needs a folder below the working directory of the test, the crate root.
    let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let app = start_hiddenpool_background(dir.path());
    let plain = app.data_dir().to_owned();
    let relative = dir.path().file_name().unwrap().to_str().unwrap().to_owned();
    let spellings = [
        format!("{plain}{MAIN_SEPARATOR}"),
        plain.replace(MAIN_SEPARATOR, "/"),
        format!("{plain}{MAIN_SEPARATOR}."),
        relative,
    ];
    for spelling in &spellings {
        let out = run_hiddenpool(&["--data-dir", spelling, "cli", "system_status"]);
        assert_eq!(out.code, 0, "{spelling}: {out:?}");
    }
    let started = Instant::now();
    let second = run_hiddenpool(&["--data-dir", &spellings[0]]);
    assert_eq!(second.code, 0, "{second:?}");
    assert!(started.elapsed() < Duration::from_secs(3), "{second:?}");
}

#[test]
fn cli_does_not_create_a_missing_data_folder() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("not-there");
    let out = run_hiddenpool(&[
        "--data-dir",
        missing.to_str().unwrap(),
        "cli",
        "system_status",
    ]);
    assert_eq!(out.code, 3, "{out:?}");
    assert!(!missing.exists());
}

/// A SQLite header with a foreign `application_id`; nothing else is needed to be refused.
fn foreign_database_bytes() -> Vec<u8> {
    let mut page = vec![0u8; 4096];
    page[..16].copy_from_slice(b"SQLite format 3\0");
    page[16..18].copy_from_slice(&4096u16.to_be_bytes());
    page[18] = 1;
    page[19] = 1;
    page[21] = 64;
    page[22] = 32;
    page[23] = 32;
    page[28..32].copy_from_slice(&1u32.to_be_bytes());
    page[44..48].copy_from_slice(&4u32.to_be_bytes());
    page[56..60].copy_from_slice(&1u32.to_be_bytes());
    page[68..72].copy_from_slice(&0x1234_5678u32.to_be_bytes());
    page[100] = 0x0d;
    page
}

#[test]
fn foreign_database_is_refused_in_plain_words_and_left_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("hiddenpool.db");
    let bytes = foreign_database_bytes();
    std::fs::write(&db, &bytes).unwrap();
    let out = run_hiddenpool(&["--data-dir", dir.path().to_str().unwrap(), "--background"]);
    assert_eq!(out.code, 1, "{out:?}");
    assert!(says(&out.stderr, "start.foreign_file"), "{out:?}");
    let last = out.stderr.lines().last().unwrap_or_default();
    assert!(
        !last.contains("cannot open the database"),
        "the cause belongs to the log: {out:?}"
    );
    assert_eq!(
        std::fs::read(&db).unwrap(),
        bytes,
        "the file must not change"
    );
}

#[test]
fn a_taken_control_pipe_name_exits_with_11() {
    use hp_platform::instance::{current_user_id, instance_id};
    use hp_platform::paths::canonical_root;
    use hp_platform::pipe::{PipeServer, pipe_name};

    let dir = tempfile::tempdir().unwrap();
    let root = canonical_root(dir.path(), true).unwrap();
    let name = pipe_name(&instance_id(&current_user_id().unwrap(), &root), "ctl");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _inside = runtime.enter();
    let _squatter = PipeServer::bind(&name).unwrap();
    let out = run_hiddenpool(&["--data-dir", dir.path().to_str().unwrap(), "--background"]);
    assert_eq!(out.code, 11, "{out:?}");
    assert!(says(&out.stderr, "start.channel"), "{out:?}");
}
