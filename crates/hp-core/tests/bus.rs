#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::time::Duration;

use common::{build_core, cli_env, test_core, ui_env};
use hp_core::{CacheKey, RequestCache, TestHooks};
use hp_domain::command::registry::CommandName;
use hp_domain::command::{Caller, CommandBus, Reply};
use hp_domain::error::ErrorCode;
use serde_json::json;

fn k(n: u32) -> CacheKey {
    CacheKey::new(
        &Caller::Cli,
        format!("00000000-0000-7000-8000-{n:012}").parse().unwrap(),
    )
}

fn reply(n: u32) -> Reply {
    Reply::Done(json!({ "n": n }))
}

#[tokio::test]
async fn repeated_request_id_returns_cached_reply() {
    let core = test_core().await;
    let env = cli_env("group_create", json!({ "name": "Shops" }));
    let first = core.dispatch(env.clone()).await.unwrap();
    let second = core.dispatch(env).await.unwrap();
    assert_eq!(first, second);
    assert_eq!(core.handler_calls(CommandName::GroupCreate), 1);
}

#[tokio::test]
async fn what_only_reads_is_not_remembered() {
    let core = test_core().await;
    let env = cli_env("settings_general_get", json!({}));
    core.dispatch(env.clone()).await.unwrap();
    core.dispatch(env).await.unwrap();
    assert_eq!(core.handler_calls(CommandName::SettingsGeneralGet), 2);
}

#[tokio::test]
async fn same_request_id_from_another_caller_is_not_a_repeat() {
    let core = test_core().await;
    let set = json!({ "db": { "backup.daily": false } });
    let cli = cli_env("settings_general_set", set.clone());
    let mut ui = ui_env("settings_general_set", set);
    ui.request_id = cli.request_id;
    core.dispatch(cli).await.unwrap();
    core.dispatch(ui).await.unwrap();
    assert_eq!(core.handler_calls(CommandName::SettingsGeneralSet), 2);
}

#[tokio::test]
async fn failed_request_is_not_cached() {
    let core = test_core().await;
    let env = cli_env(
        "settings_general_set",
        json!({ "db": { "trash.retention_days": 5 } }),
    );
    assert!(core.dispatch(env.clone()).await.is_err());
    assert!(core.dispatch(env).await.is_err());
    assert_eq!(core.handler_calls(CommandName::SettingsGeneralSet), 2);
}

#[tokio::test]
async fn ninth_concurrent_cli_command_is_busy() {
    let core = build_core(TestHooks::delay(
        CommandName::SystemStatus,
        Duration::from_millis(300),
    ))
    .await;
    let calls: Vec<_> = (0..9)
        .map(|_| core.dispatch(cli_env("system_status", json!({}))))
        .collect();
    let results = futures::future::join_all(calls).await;
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Err(e) if e.code == ErrorCode::Busy && e.retryable))
            .count(),
        1
    );
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 8);
    // The slots come back once the commands finish.
    assert!(
        core.dispatch(cli_env("system_status", json!({})))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn ui_has_no_concurrency_limit() {
    let core = build_core(TestHooks::delay(
        CommandName::SystemStatus,
        Duration::from_millis(200),
    ))
    .await;
    let calls: Vec<_> = (0..50)
        .map(|_| core.dispatch(ui_env("system_status", json!({}))))
        .collect();
    let results = futures::future::join_all(calls).await;
    assert!(results.iter().all(Result::is_ok));
}

#[tokio::test]
async fn status_reports_version_and_limits() {
    let core = test_core().await;
    let Reply::Done(v) = core
        .dispatch(ui_env("system_status", json!({})))
        .await
        .unwrap()
    else {
        panic!("expected Done");
    };
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(v["limits"]["parallel_launches"], 4);
}

#[test]
fn cache_evicts_oldest_beyond_capacity() {
    let mut c = RequestCache::new(Duration::from_secs(600), 2);
    c.insert(k(1), reply(1));
    c.insert(k(2), reply(2));
    c.insert(k(3), reply(3));
    assert!(c.get(&k(1)).is_none() && c.get(&k(3)).is_some());
    assert_eq!(c.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn cache_entries_expire_after_ttl() {
    let mut c = RequestCache::new(Duration::from_secs(600), 10);
    c.insert(k(1), reply(1));
    tokio::time::advance(Duration::from_secs(599)).await;
    assert!(c.get(&k(1)).is_some());
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(c.get(&k(1)).is_none());
    assert!(c.is_empty());
}
