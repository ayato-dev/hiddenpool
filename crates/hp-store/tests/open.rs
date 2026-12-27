#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "helpers of integration tests"
)]

use std::path::Path;

use hp_domain::Clock;
use hp_store::{StoreError, open_database, want_back};
use rusqlite::Connection;

struct FakeClock(i64);

impl FakeClock {
    fn at(ms: i64) -> Self {
        Self(ms)
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        self.0
    }
}

fn pragma_i64(c: &Connection, name: &str) -> i64 {
    c.pragma_query_value(None, name, |r| r.get(0)).unwrap()
}

fn pragma_str(c: &Connection, name: &str) -> String {
    c.pragma_query_value(None, name, |r| r.get(0)).unwrap()
}

fn write_sqlite_with_application_id(path: &Path, id: i64) {
    let c = Connection::open(path).unwrap();
    c.execute_batch("CREATE TABLE t (x)").unwrap();
    c.pragma_update(None, "application_id", id).unwrap();
}

fn create_db_with_user_version(root: &Path, version: i64) {
    let c = Connection::open(root.join("hiddenpool.db")).unwrap();
    c.execute_batch("CREATE TABLE t (x)").unwrap();
    c.pragma_update(None, "user_version", version).unwrap();
}

#[test]
fn new_database_gets_application_id_and_wal() {
    let d = tempfile::tempdir().unwrap();
    let c = open_database(d.path(), &FakeClock::at(0)).unwrap();
    assert_eq!(pragma_i64(&c, "application_id"), 0x4850_4442);
    assert_eq!(pragma_str(&c, "journal_mode"), "wal");
    assert_eq!(pragma_i64(&c, "foreign_keys"), 1);
    assert_eq!(pragma_i64(&c, "secure_delete"), 1);
    assert_eq!(pragma_i64(&c, "fullfsync"), 1);
    assert_eq!(pragma_i64(&c, "user_version"), hp_store::LATEST_SCHEMA);
    assert!(
        !d.path().join("backups").exists(),
        "nothing to back up in a new file"
    );
}

#[test]
fn foreign_sqlite_file_is_refused_and_left_untouched() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("hiddenpool.db");
    write_sqlite_with_application_id(&path, 0x1234);
    let before = std::fs::read(&path).unwrap();
    assert!(matches!(
        open_database(d.path(), &FakeClock::at(0)),
        Err(StoreError::ForeignFile(_))
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn newer_schema_is_refused() {
    let d = tempfile::tempdir().unwrap();
    create_db_with_user_version(d.path(), 999);
    let before = std::fs::read(d.path().join("hiddenpool.db")).unwrap();
    assert!(matches!(
        open_database(d.path(), &FakeClock::at(0)),
        Err(StoreError::NewerSchema { found: 999, .. })
    ));
    assert_eq!(
        std::fs::read(d.path().join("hiddenpool.db")).unwrap(),
        before
    );
}

#[test]
fn pending_migration_makes_a_backup_first() {
    let d = tempfile::tempdir().unwrap();
    create_db_with_user_version(d.path(), 0);
    open_database(d.path(), &FakeClock::at(0)).unwrap();
    let dir = d.path().join("backups/pre-migrate");
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names.contains(&"hiddenpool-19700101-000000-s0.db".to_owned()),
        "{names:?}"
    );
    assert!(
        names.contains(&"hiddenpool-19700101-000000-s0.json".to_owned()),
        "{names:?}"
    );
    let backup = Connection::open(dir.join("hiddenpool-19700101-000000-s0.db")).unwrap();
    let tables: i64 = backup
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 't'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 1, "the copy holds the pre-migration data");
}

#[test]
fn garbage_file_is_corrupted_not_overwritten() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("hiddenpool.db");
    std::fs::write(&path, vec![0x41u8; 4096]).unwrap();
    let result = open_database(d.path(), &FakeClock::at(0));
    assert!(
        matches!(result, Err(StoreError::Corrupted(_))),
        "{result:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), vec![0x41u8; 4096]);
}

#[test]
fn reopening_a_current_database_makes_no_backup() {
    let d = tempfile::tempdir().unwrap();
    drop(open_database(d.path(), &FakeClock::at(0)).unwrap());
    drop(open_database(d.path(), &FakeClock::at(1000)).unwrap());
    assert!(!d.path().join("backups").exists());
}

#[test]
fn only_the_three_latest_pre_migrate_copies_are_kept() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..5 {
        create_db_with_user_version(d.path(), 0);
        open_database(d.path(), &FakeClock::at(i * 1000)).unwrap();
        std::fs::remove_file(d.path().join("hiddenpool.db")).unwrap();
        let _ = std::fs::remove_file(d.path().join("hiddenpool.db-wal"));
        let _ = std::fs::remove_file(d.path().join("hiddenpool.db-shm"));
    }
    let dbs = std::fs::read_dir(d.path().join("backups/pre-migrate"))
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "db")
        })
        .count();
    assert_eq!(dbs, 3);
}

fn names(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

/// The key of an open profile may be in it.
#[test]
fn nothing_is_left_of_a_copy_that_fails() {
    let d = tempfile::tempdir().unwrap();
    create_db_with_user_version(d.path(), 0);
    let folder = d.path().join("backups/pre-migrate");
    let taken = "hiddenpool-19700101-000000-s0.db";
    std::fs::create_dir_all(folder.join(taken).join("x")).unwrap();
    assert!(open_database(d.path(), &FakeClock::at(0)).is_err());
    assert_eq!(names(&folder), [taken]);
}

#[test]
fn half_a_copy_goes_at_the_next_start() {
    let d = tempfile::tempdir().unwrap();
    let folder = d.path().join("backups/daily");
    std::fs::create_dir_all(&folder).unwrap();
    let whole = "hiddenpool-a.db";
    let halves = ["hiddenpool-b.db.tmp", "hiddenpool-b.db.tmp-journal"];
    for name in [whole, "films.db.tmp"].iter().chain(&halves) {
        std::fs::write(folder.join(name), "").unwrap();
    }
    open_database(d.path(), &FakeClock::at(0)).unwrap();
    let mut left = names(&folder);
    left.sort();
    assert_eq!(left, ["films.db.tmp", whole]);
}

/// Whatever a copy has replaced lies there only for a while, even when nobody could read it. What
/// was written last is in the journal beside it.
#[test]
fn only_the_three_latest_broken_databases_are_kept() {
    let d = tempfile::tempdir().unwrap();
    let database = d.path().join("hiddenpool.db");
    let journal = database.with_extension("db-wal");
    drop(open_database(d.path(), &FakeClock::at(0)).unwrap());
    let conn = open_database(d.path(), &FakeClock::at(0)).unwrap();
    conn.execute_batch("INSERT INTO setting VALUES ('last', '1', 0)")
        .unwrap();
    let last = std::fs::read(&journal).unwrap();
    drop(conn);
    let daily = d.path().join("backups/daily");
    std::fs::create_dir_all(&daily).unwrap();
    std::fs::copy(&database, daily.join("good.db")).unwrap();
    let label = r#"{ "created_at": 0, "schema": 1, "app_version": "" }"#;
    std::fs::write(daily.join("good.json"), label).unwrap();
    let aside = d.path().join("backups/pre-restore");
    std::fs::create_dir(&aside).unwrap();
    std::fs::write(aside.join("of the person.db"), "").unwrap();
    for i in 1..=5 {
        std::fs::write(&database, format!("broken {i}")).unwrap();
        std::fs::write(&journal, &last).unwrap();
        want_back(d.path(), "daily/good.db").unwrap();
        open_database(d.path(), &FakeClock::at(i * 1000)).unwrap();
    }
    let mut kept = names(&aside);
    kept.sort();
    assert_eq!(kept.pop().unwrap(), "of the person.db");
    let stamps = ["000003", "000004", "000005"];
    let wanted = stamps.map(|stamp| format!("hiddenpool-19700101-{stamp}-broken.db"));
    let wanted = wanted.map(|name| [name.clone(), format!("{name}-wal")]);
    assert_eq!(kept, wanted.concat());
    assert_eq!(std::fs::read(aside.join(&kept[5])).unwrap(), last);
}

#[test]
fn data_root_with_cyrillic_and_spaces() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("Иван Петров").join("HiddenPool");
    let c = open_database(&root, &FakeClock::at(0)).unwrap();
    assert_eq!(pragma_i64(&c, "application_id"), 0x4850_4442);
}
