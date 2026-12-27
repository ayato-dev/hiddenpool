#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::time::Duration;

use common::{cli_env, test_core, test_core_with_events, ui_env};
use hp_core::Core;
use hp_domain::command::{Caller, CommandBus, OperationOutcome, Reply};
use hp_domain::error::ErrorCode;
use hp_domain::event::{CoreEvent, OperationEvent, OperationProgress, ProgressDetail, StepKind};
use hp_domain::id::OperationId;
use serde_json::{Value, json};
use tokio::sync::broadcast;

fn step(op_id: OperationId, i: u8) -> OperationProgress {
    OperationProgress {
        op_id,
        step: StepKind::Shutdown,
        step_index: 0,
        step_count: 1,
        fraction: Some(f32::from(i) / 100.0),
        detail: ProgressDetail::None,
    }
}

async fn finished_op(core: &Core) -> OperationId {
    let (op, _token) = core.registry().start("test", &Caller::Ui).await.unwrap();
    core.registry()
        .finish(op, OperationOutcome::Succeeded(Value::Null))
        .await;
    op
}

fn drain_progress(events: &mut broadcast::Receiver<CoreEvent>) -> Vec<OperationProgress> {
    let mut out = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let CoreEvent::Operation(OperationEvent::Progress(p)) = event {
            out.push(p);
        }
    }
    out
}

#[tokio::test(start_paused = true)]
async fn progress_is_throttled_to_10_per_second_but_last_value_arrives() {
    let (core, mut events) = test_core_with_events().await;
    let (op, _token) = core.registry().start("test", &Caller::Ui).await.unwrap();
    for i in 0..100 {
        core.registry().progress(step(op, i)).await;
    }
    tokio::time::advance(Duration::from_secs(1)).await;
    // Let the registry's timer run before looking at the channel.
    tokio::time::sleep(Duration::from_millis(1)).await;
    let progress = drain_progress(&mut events);
    assert!(progress.len() <= 11, "{} events", progress.len());
    assert_eq!(progress.last().unwrap().fraction, step(op, 99).fraction);
}

#[tokio::test(start_paused = true)]
async fn finishing_flushes_the_held_progress_before_the_outcome() {
    let (core, mut events) = test_core_with_events().await;
    let (op, _token) = core.registry().start("test", &Caller::Ui).await.unwrap();
    core.registry().progress(step(op, 1)).await;
    core.registry().progress(step(op, 2)).await;
    core.registry()
        .finish(op, OperationOutcome::Cancelled)
        .await;
    let mut seen = Vec::new();
    while let Ok(CoreEvent::Operation(event)) = events.try_recv() {
        seen.push(event);
    }
    let kinds: Vec<_> = seen
        .iter()
        .map(|e| match e {
            OperationEvent::Started { .. } => "started",
            OperationEvent::Progress(_) => "progress",
            OperationEvent::Finished { .. } => "finished",
        })
        .collect();
    assert_eq!(kinds, ["started", "progress", "progress", "finished"]);
}

#[tokio::test]
async fn cancelling_finished_operation_succeeds_without_effect() {
    let core = test_core().await;
    let op = finished_op(&core).await;
    assert!(
        core.dispatch(cli_env("operation_cancel", json!({"op_id": op})))
            .await
            .is_ok()
    );
    let info = core.registry().get(op).await.unwrap();
    assert_eq!(info.outcome, Some(OperationOutcome::Succeeded(Value::Null)));
}

#[tokio::test]
async fn cancelling_a_running_operation_cancels_its_token() {
    let core = test_core().await;
    let (op, token) = core.registry().start("test", &Caller::Ui).await.unwrap();
    core.dispatch(cli_env("operation_cancel", json!({"op_id": op})))
        .await
        .unwrap();
    assert!(token.is_cancelled());
    core.registry()
        .finish(op, OperationOutcome::Cancelled)
        .await;
    let outcome = core.wait(op, Duration::from_secs(1)).await.unwrap();
    assert_eq!(outcome, OperationOutcome::Cancelled);
}

#[tokio::test(start_paused = true)]
async fn finished_results_expire_after_10_minutes() {
    let core = test_core().await;
    let op = finished_op(&core).await;
    tokio::time::advance(Duration::from_secs(599)).await;
    assert!(core.registry().get(op).await.is_some());
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(core.registry().get(op).await.is_none());
    let err = core
        .dispatch(cli_env("operation_get", json!({"op_id": op})))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ValidationError);
}

#[tokio::test]
async fn wait_times_out_and_reports_unknown_operations() {
    let core = test_core().await;
    let (op, _token) = core.registry().start("test", &Caller::Ui).await.unwrap();
    let err = core.wait(op, Duration::from_millis(50)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout);
    let err = core
        .wait(OperationId::new(), Duration::from_millis(50))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ValidationError);
}

#[tokio::test]
async fn snapshot_lists_operations() {
    let core = test_core().await;
    let op = finished_op(&core).await;
    let Reply::Done(v) = core
        .dispatch(ui_env("system_snapshot", json!({})))
        .await
        .unwrap()
    else {
        panic!("expected Done");
    };
    assert_eq!(v["operations"][0]["op_id"], op.to_string());
    assert_eq!(v["settings_revision"], 0);
}

#[tokio::test]
async fn app_quit_closes_store_and_fires_shutdown() {
    let (core, mut events) = test_core_with_events().await;
    let Reply::Started(r) = core.dispatch(ui_env("app_quit", json!({}))).await.unwrap() else {
        panic!("expected Started");
    };
    assert!(!r.already_running);
    assert!(matches!(
        core.wait(r.op_id, Duration::from_secs(5)).await.unwrap(),
        OperationOutcome::Succeeded(_)
    ));
    assert!(core.shutdown_signal().is_triggered());
    // The store is closed: a later write fails instead of hanging.
    let err = core
        .dispatch(ui_env(
            "settings_general_set",
            json!({"db": {"mcp.enabled": true}}),
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::StorageError);
    // Started, progress and Finished all reached the event channel.
    let mut finished = false;
    while let Ok(event) = events.try_recv() {
        finished |= matches!(event, CoreEvent::Operation(OperationEvent::Finished { .. }));
    }
    assert!(finished);
}

/// What is half done is taken back before the database closes.
#[tokio::test]
async fn app_quit_breaks_off_what_goes_on_and_waits_for_it() {
    let core = test_core().await;
    let (op, token) = core.registry().start("test", &Caller::Ui).await.unwrap();
    let copy = json!({ "name": "daily/none.db" });
    let refused = core.dispatch(ui_env("backup_restore", copy)).await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::Busy);
    let Reply::Started(quit) = core.dispatch(ui_env("app_quit", json!({}))).await.unwrap() else {
        panic!("expected Started");
    };
    token.cancelled().await;
    let late = core.wait(quit.op_id, Duration::from_millis(300)).await;
    assert_eq!(late.unwrap_err().code, ErrorCode::Timeout);
    core.dispatch(ui_env("group_create", json!({ "name": "Last" })))
        .await
        .unwrap();
    core.registry()
        .finish(op, OperationOutcome::Cancelled)
        .await;
    let ended = core.wait(quit.op_id, Duration::from_secs(5)).await;
    assert!(matches!(ended, Ok(OperationOutcome::Succeeded(_))));
}

/// The interface hears of the end and sends what is still being typed.
#[tokio::test]
async fn app_quit_waits_for_whoever_has_something_to_save() {
    let core = test_core().await;
    let saves = core.shutdown_signal().hold();
    let Reply::Started(quit) = core.dispatch(cli_env("app_quit", json!({}))).await.unwrap() else {
        panic!("expected Started");
    };
    core.shutdown_signal().begins().await;
    let late = core.wait(quit.op_id, Duration::from_millis(300)).await;
    assert_eq!(late.unwrap_err().code, ErrorCode::Timeout);
    core.dispatch(ui_env("group_create", json!({ "name": "Last" })))
        .await
        .unwrap();
    drop(saves);
    let ended = core.wait(quit.op_id, Duration::from_secs(5)).await;
    assert!(matches!(ended, Ok(OperationOutcome::Succeeded(_))));
}

#[tokio::test]
async fn second_app_quit_joins_the_running_one() {
    let core = test_core().await;
    let Reply::Started(first) = core.dispatch(ui_env("app_quit", json!({}))).await.unwrap() else {
        panic!("expected Started");
    };
    let Reply::Started(second) = core.dispatch(ui_env("app_quit", json!({}))).await.unwrap() else {
        panic!("expected Started");
    };
    assert_eq!(first.op_id, second.op_id);
    assert!(second.already_running);
}
