#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::time::Duration;

use common::{build_core, cli_env, test_core, ui_env};
use hp_core::TestHooks;
use hp_domain::command::registry::CommandName;
use hp_domain::command::{CommandBus, Reply};
use hp_domain::error::ErrorCode;
use serde_json::json;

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
