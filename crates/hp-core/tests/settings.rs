#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::PathBuf;

use common::{cli_env, next_event, test_core, test_core_with_events, ui_env};
use hp_core::{load_file_settings, save_file_settings};
use hp_domain::SystemClock;
use hp_domain::command::{CommandBus, Reply};
use hp_domain::error::ErrorCode;
use hp_domain::event::CoreEvent;
use hp_domain::settings::FileSettings;
use serde_json::json;

fn write_toml(text: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, text).unwrap();
    (dir, path)
}

#[test]
fn garbage_file_is_backed_up_and_defaults_used() {
    let (_dir, p) = write_toml("this is { not toml");
    let load = load_file_settings(&p, &SystemClock);
    assert_eq!(load.settings, FileSettings::default());
    let backup = load.damaged_backup.as_ref().unwrap();
    assert!(backup.exists());
    assert_eq!(
        std::fs::read_to_string(backup).unwrap(),
        "this is { not toml"
    );
    assert!(
        backup
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("settings.toml.damaged-")
    );
    // The damaged file was replaced by valid defaults.
    assert_eq!(
        load_file_settings(&p, &SystemClock).settings,
        FileSettings::default()
    );
    assert!(
        load_file_settings(&p, &SystemClock)
            .damaged_backup
            .is_none()
    );
}

#[test]
fn file_that_is_not_utf8_counts_as_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("settings.toml");
    std::fs::write(&p, [0xff, 0xfe, 0x00, 0x41]).unwrap();
    let load = load_file_settings(&p, &SystemClock);
    assert!(load.damaged_backup.is_some());
}

#[test]
fn missing_file_means_defaults_without_backup() {
    let dir = tempfile::tempdir().unwrap();
    let load = load_file_settings(&dir.path().join("settings.toml"), &SystemClock);
    assert_eq!(load.settings, FileSettings::default());
    assert!(load.damaged_backup.is_none() && load.corrections.is_empty());
}

#[test]
fn hand_edited_values_out_of_range_are_corrected() {
    let (_dir, p) = write_toml("[limits]\nparallel_checks = 500\nparallel_launches = -3\n");
    let load = load_file_settings(&p, &SystemClock);
    assert_eq!(load.settings.limits.parallel_checks, 64);
    assert_eq!(load.settings.limits.parallel_launches, 1);
    assert_eq!(load.corrections[1].key, "limits.parallel_checks");
    assert_eq!(load.corrections.len(), 2);
    assert!(load.damaged_backup.is_none());
}

#[test]
fn unknown_keys_are_ignored_and_not_saved() {
    // The second and the last one are of an older version.
    let (_dir, p) = write_toml(
        "[future]\nx = 1\n[profile_crypto]\nkdf_t = 4\n[limits]\nparallel_launches = 9\nparallel_downloads = 2\n",
    );
    let load = load_file_settings(&p, &SystemClock);
    assert!(load.damaged_backup.is_none());
    assert_eq!(load.settings.limits.parallel_launches, 9);
    save_file_settings(&p, &load.settings).unwrap();
    let saved = std::fs::read_to_string(&p).unwrap();
    assert!(
        !saved.contains("future") && !saved.contains("kdf"),
        "{saved}"
    );
}

#[test]
fn saved_settings_load_back_and_leave_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("settings.toml");
    let mut settings = FileSettings::default();
    settings.app.close_to_tray = Some(true);
    settings.limits.parallel_launches = 9;
    save_file_settings(&p, &settings).unwrap();
    assert_eq!(load_file_settings(&p, &SystemClock).settings, settings);
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["settings.toml"]);
}

#[tokio::test]
async fn set_publishes_settings_changed() {
    let (core, mut events) = test_core_with_events().await;
    core.dispatch(cli_env(
        "settings_general_set",
        json!({"db": {"mcp.enabled": true}}),
    ))
    .await
    .unwrap();
    assert!(matches!(
        next_event(&mut events).await,
        CoreEvent::SettingsChanged { revision: 1 }
    ));
}

#[tokio::test]
async fn set_with_both_halves_persists_both_and_counts_one_revision() {
    let core = test_core().await;
    let mut file = FileSettings::default();
    file.limits.parallel_checks = 500;
    let Reply::Done(view) = core
        .dispatch(cli_env(
            "settings_general_set",
            json!({"file": file, "db": {"backup.daily": false}}),
        ))
        .await
        .unwrap()
    else {
        panic!("expected Done");
    };
    assert_eq!(view["revision"], 1);
    assert_eq!(view["file"]["limits"]["parallel_checks"], 64);
    assert_eq!(view["corrections"][0]["key"], "limits.parallel_checks");
    // On disk and in the database, not only in memory.
    let on_disk = load_file_settings(&core.dir.path().join("settings.toml"), &SystemClock);
    assert_eq!(on_disk.settings.limits.parallel_checks, 64);
    let stored = core.settings().view().await;
    assert!(!stored.db.backup_daily);
    let rows = core
        .store
        .count_for_test("SELECT COUNT(*) FROM setting")
        .await
        .unwrap();
    assert_eq!(rows, 1, "only the difference from the defaults is stored");
}

#[tokio::test]
async fn invalid_database_value_is_a_validation_error_and_changes_nothing() {
    let core = test_core().await;
    let err = core
        .dispatch(cli_env(
            "settings_general_set",
            json!({"db": {"trash.retention_days": 5}}),
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ValidationError);
    assert_eq!(core.settings().view().await.revision, 0);
}

#[tokio::test]
async fn open_combines_file_corrections_and_stored_database_keys() {
    use hp_core::SettingsService;
    use hp_domain::settings::Settings;
    use hp_store::Store;
    use std::sync::Arc;

    let (dir, path) = write_toml("[limits]\nparallel_launches = 99\n");
    let store = Store::open(dir.path(), Arc::new(SystemClock))
        .await
        .unwrap();
    let stored = Settings {
        backup_daily: false,
        ..Settings::default()
    };
    store.settings().put(&stored).await.unwrap();
    let loaded = load_file_settings(&path, &SystemClock);
    let service = SettingsService::open(&store, path, loaded).await.unwrap();
    let view = service.view().await;
    assert_eq!(view.file.limits.parallel_launches, 16);
    assert_eq!(view.corrections[0].key, "limits.parallel_launches");
    assert!(!view.db.backup_daily);
    assert_eq!(view.revision, 0);
}

/// Something has held the file at the start. A folder cannot be read either.
#[tokio::test]
async fn settings_nobody_could_read_are_not_written_over() {
    use hp_core::SettingsService;
    use hp_domain::command::settings::SettingsGeneralSet;
    use hp_domain::settings::Theme;
    use hp_store::Store;
    use std::sync::Arc;

    let own = "[ui]\ntheme = \"dark\"\n";
    let (dir, path) = write_toml(own);
    let held = path.with_extension("held");
    std::fs::rename(&path, &held).unwrap();
    std::fs::create_dir(&path).unwrap();
    let loaded = load_file_settings(&path, &SystemClock);
    assert!(loaded.is_out_of_reach && loaded.damaged_backup.is_none());
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(held, &path).unwrap();

    let store = Store::open(dir.path(), Arc::new(SystemClock));
    let store = store.await.unwrap();
    let service = SettingsService::open(&store, path.clone(), loaded).await;
    let service = service.unwrap();
    let change = SettingsGeneralSet {
        file: Some(json!({ "ui": { "theme": "light" } })),
        db: None,
    };
    let view = service.set(change).await.unwrap();
    assert_eq!(view.file.ui.theme, Theme::Light);
    assert_eq!(std::fs::read_to_string(path).unwrap(), own);
}

async fn view_of(core: &common::TestCore) -> serde_json::Value {
    let Reply::Done(view) = core
        .dispatch(cli_env("settings_general_get", json!({})))
        .await
        .unwrap()
    else {
        panic!("expected Done");
    };
    view
}

#[tokio::test]
async fn partial_sets_keep_each_others_keys() {
    let core = test_core().await;
    core.dispatch(cli_env(
        "settings_general_set",
        json!({"db": {"mcp.enabled": true}, "file": {"limits": {"parallel_launches": 8}}}),
    ))
    .await
    .unwrap();
    core.dispatch(cli_env(
        "settings_general_set",
        json!({"db": {"backup.daily": false}, "file": {"limits": {"parallel_checks": 20}}}),
    ))
    .await
    .unwrap();
    let view = view_of(&core).await;
    assert_eq!(view["db"]["mcp.enabled"], true);
    assert_eq!(view["db"]["backup.daily"], false);
    assert_eq!(view["file"]["limits"]["parallel_launches"], 8);
    assert_eq!(view["file"]["limits"]["parallel_checks"], 20);
}

#[tokio::test]
async fn null_is_a_value_not_a_deletion() {
    let core = test_core().await;
    core.dispatch(cli_env(
        "settings_general_set",
        json!({"db": {"trash.retention_days": null}}),
    ))
    .await
    .unwrap();
    assert_eq!(
        view_of(&core).await["db"]["trash.retention_days"],
        json!(null)
    );
}

#[tokio::test]
async fn set_that_is_not_an_object_is_a_validation_error() {
    let core = test_core().await;
    let err = core
        .dispatch(cli_env("settings_general_set", json!({"db": 5})))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ValidationError);
}

#[test]
fn a_bad_enum_value_is_corrected_and_the_rest_of_the_file_is_kept() {
    let (dir, p) = write_toml(
        "[paths]\nprofiles_dir = \"D:\\\\moved\\\\profiles\"\n[log]\nlevel = \"verbose\"\n[ui]\ntheme = \"dark\"\nlanguage = \"klingon\"\n",
    );
    let load = load_file_settings(&p, &SystemClock);
    assert!(load.damaged_backup.is_none());
    assert_eq!(load.settings.log.level, hp_domain::settings::LogLevel::Info);
    assert_eq!(
        load.settings.ui.language,
        hp_domain::settings::Language::System
    );
    assert_eq!(load.settings.ui.theme, hp_domain::settings::Theme::Dark);
    let keys: Vec<_> = load.corrections.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(keys, ["ui.language", "log.level"]);
    assert_eq!(load.corrections[1].value, "info");
    let files = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(files, 1, "no .damaged-* copy");
}

#[tokio::test]
async fn closed_store_with_both_halves_changes_nothing_and_publishes_nothing() {
    let (core, mut events) = test_core_with_events().await;
    core.store.clone().close().await.unwrap();
    let err = core
        .dispatch(cli_env(
            "settings_general_set",
            json!({"db": {"mcp.enabled": true}, "file": {"limits": {"parallel_launches": 8}}}),
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::StorageError);
    assert_eq!(core.settings().view().await.revision, 0);
    assert!(!core.dir.path().join("settings.toml").exists());
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn half_saved_set_still_tells_subscribers_about_the_change() {
    let (core, mut events) = test_core_with_events().await;
    // A folder where settings.toml should be: the file half cannot be written.
    std::fs::create_dir(core.dir.path().join("settings.toml")).unwrap();
    core.dispatch(cli_env(
        "settings_general_set",
        json!({"db": {"mcp.enabled": true}, "file": {"limits": {"parallel_launches": 8}}}),
    ))
    .await
    .unwrap_err();
    assert_eq!(core.settings().view().await.revision, 1);
    assert!(matches!(
        next_event(&mut events).await,
        CoreEvent::SettingsChanged { revision: 1 }
    ));
    // The door for agents goes by it as well.
    let agents = core.dispatch(ui_env("agent_list", json!({}))).await;
    let Ok(Reply::Done(agents)) = agents else {
        panic!("no agents: {agents:?}");
    };
    assert_eq!(agents["door"]["state"], "open");
}
