#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "helpers of integration tests"
)]

use std::sync::Arc;
use std::time::Instant;

use hp_domain::Clock;
use hp_domain::settings::{DirectPolicy, Settings};
use hp_store::{Store, StoreError};

struct FakeClock;

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        1_700_000_000_000
    }
}

fn fake_clock() -> Arc<dyn Clock> {
    Arc::new(FakeClock)
}

async fn count_settings(store: &Store) -> i64 {
    store
        .count_for_test("SELECT COUNT(*) FROM setting")
        .await
        .unwrap()
}

#[tokio::test]
async fn settings_survive_reopen() {
    let d = tempfile::tempdir().unwrap();
    let store = Store::open(d.path(), fake_clock()).await.unwrap();
    let s = Settings {
        mcp_enabled: true,
        ..Settings::default()
    };
    store.settings().put(&s).await.unwrap();
    store.close().await.unwrap();
    let store = Store::open(d.path(), fake_clock()).await.unwrap();
    assert!(store.settings().get().await.unwrap().mcp_enabled);
    store.close().await.unwrap();
}

/// Which of the jobs have been written, as their callers hear it.
async fn as_one_group(store: &Store, jobs: [&'static str; 3]) -> Vec<bool> {
    // The writer is parked, so all of them wait in the queue and are taken together.
    let hold = store.hold_writer_for_test().await;
    let mut tasks = Vec::new();
    let deadline = Instant::now() + std::time::Duration::from_secs(10);
    for sql in jobs {
        let of_job = store.clone();
        tasks.push(tokio::spawn(async move {
            of_job.write_raw_for_test(sql).await.is_ok()
        }));
        while store.queued_for_test() < tasks.len() {
            assert!(Instant::now() < deadline, "the job was not queued");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }
    hold.release().await;
    let mut done = Vec::new();
    for task in tasks {
        done.push(task.await.unwrap());
    }
    done
}

#[tokio::test]
async fn failing_job_does_not_roll_back_its_group_neighbours() {
    let d = tempfile::tempdir().unwrap();
    let store = Store::open(d.path(), fake_clock()).await.unwrap();
    // The first statement succeeds and the second breaks the CHECK: only a savepoint can take
    // the first one back, since SQLite itself aborts just the failing statement.
    let done = as_one_group(
        &store,
        [
            "INSERT INTO setting VALUES ('a', '1', 0)",
            "INSERT INTO setting VALUES ('b1', '1', 0); INSERT INTO setting VALUES ('b2', 'not json', 0)",
            "INSERT INTO setting VALUES ('c', '1', 0)",
        ],
    );
    assert_eq!(done.await, [true, false, true]);
    assert_eq!(count_settings(&store).await, 2);
    let b1 = store
        .count_for_test("SELECT COUNT(*) FROM setting WHERE key = 'b1'")
        .await
        .unwrap();
    assert_eq!(b1, 0, "the failed job left a row behind");
}

/// A full disk makes SQLite take the whole transaction back in the middle of it.
#[tokio::test]
async fn whoever_hears_of_a_failure_has_written_nothing() {
    let d = tempfile::tempdir().unwrap();
    let store = Store::open(d.path(), fake_clock()).await.unwrap();
    let done = as_one_group(
        &store,
        [
            "INSERT INTO setting VALUES ('a', '1', 0)",
            "ROLLBACK; INSERT INTO setting VALUES ('b', 'not json', 0)",
            "INSERT INTO setting VALUES ('c', '1', 0)",
        ],
    );
    assert_eq!(done.await, [false, false, false]);
    assert_eq!(count_settings(&store).await, 0);
    // The next ones have nothing to do with it.
    store
        .settings()
        .put(&Settings {
            mcp_enabled: true,
            ..Settings::default()
        })
        .await
        .unwrap();
    assert_eq!(count_settings(&store).await, 1);
}

#[tokio::test]
async fn write_after_close_is_writer_gone() {
    let d = tempfile::tempdir().unwrap();
    let store = Store::open(d.path(), fake_clock()).await.unwrap();
    let clone = store.clone();
    store.close().await.unwrap();
    assert!(matches!(
        clone.settings().put(&Settings::default()).await,
        Err(StoreError::WriterGone)
    ));
}

#[tokio::test]
async fn returning_to_defaults_removes_the_key() {
    let d = tempfile::tempdir().unwrap();
    let store = Store::open(d.path(), fake_clock()).await.unwrap();
    let s = Settings {
        launch_direct_policy: DirectPolicy::Deny,
        trash_retention_days: None,
        ..Settings::default()
    };
    store.settings().put(&s).await.unwrap();
    assert_eq!(count_settings(&store).await, 2);
    assert_eq!(store.settings().get().await.unwrap(), s);

    store.settings().put(&Settings::default()).await.unwrap();
    assert_eq!(count_settings(&store).await, 0);
    assert_eq!(store.settings().get().await.unwrap(), Settings::default());
}

#[tokio::test]
async fn keys_from_a_newer_version_survive_a_put() {
    let d = tempfile::tempdir().unwrap();
    let store = Store::open(d.path(), fake_clock()).await.unwrap();
    store
        .write_raw_for_test("INSERT INTO setting VALUES ('future.key', '\"x\"', 0)")
        .await
        .unwrap();
    store.settings().put(&Settings::default()).await.unwrap();
    assert_eq!(count_settings(&store).await, 1);
    assert_eq!(store.settings().get().await.unwrap(), Settings::default());
}

#[tokio::test]
async fn invalid_settings_are_not_written() {
    let d = tempfile::tempdir().unwrap();
    let store = Store::open(d.path(), fake_clock()).await.unwrap();
    let s = Settings {
        trash_retention_days: Some(5),
        ..Settings::default()
    };
    assert!(matches!(
        store.settings().put(&s).await,
        Err(StoreError::Settings(_))
    ));
    assert_eq!(count_settings(&store).await, 0);
}

#[tokio::test]
async fn many_concurrent_writes_all_land() {
    let d = tempfile::tempdir().unwrap();
    let store = Store::open(d.path(), fake_clock()).await.unwrap();
    let mut tasks = Vec::new();
    for i in 0..200 {
        let store = store.clone();
        tasks.push(tokio::spawn(async move {
            let sql: &'static str =
                Box::leak(format!("INSERT INTO setting VALUES ('k{i}', '1', 0)").into_boxed_str());
            store.write_raw_for_test(sql).await
        }));
    }
    for t in tasks {
        t.await.unwrap().unwrap();
    }
    assert_eq!(count_settings(&store).await, 200);
    store.close().await.unwrap();
}

#[tokio::test]
async fn a_clean_close_leaves_only_the_database_file() {
    let d = tempfile::tempdir().unwrap();
    let store = Store::open(d.path(), fake_clock()).await.unwrap();
    store
        .settings()
        .put(&Settings {
            mcp_enabled: true,
            ..Settings::default()
        })
        .await
        .unwrap();
    // A read in flight must not keep the file open either.
    assert_eq!(count_settings(&store).await, 1);
    store.close().await.unwrap();
    let mut names: Vec<_> = std::fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["hiddenpool.db"]);
}

#[tokio::test(start_paused = true)]
async fn a_write_free_half_minute_ends_with_a_passive_checkpoint() {
    let d = tempfile::tempdir().unwrap();
    let store = Store::open(d.path(), fake_clock()).await.unwrap();
    store
        .write_raw_for_test("INSERT INTO setting VALUES ('a', '1', 0)")
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(65)).await;
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    while store.idle_checkpoints_for_test() == 0 {
        assert!(Instant::now() < deadline, "no idle checkpoint happened");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Nothing was written since: the next idle stretch does not checkpoint again.
    tokio::time::sleep(std::time::Duration::from_secs(65)).await;
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(store.idle_checkpoints_for_test(), 1);
}
