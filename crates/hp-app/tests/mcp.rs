//! A program with agents starts `hiddenpool mcp`, as Claude Code or Cursor does.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{run_console, run_hiddenpool, says};
use hp_domain::SystemClock;
use hp_domain::agent::Rights;
use hp_domain::profile::AgentName;
use hp_domain::settings::Settings;
use hp_store::{KeyMark, Store};
use rmcp::ServiceExt as _;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::TokioChildProcess;
use sha2::{Digest as _, Sha256};

const KEY: &str = "hpmcp_for_a_test";

/// The person lets an agent in while the program does not run.
async fn let_in(data: &Path) {
    let store = Store::open(data, Arc::new(SystemClock)).await.unwrap();
    let mark = KeyMark {
        hash: Sha256::digest(KEY).into(),
        hint: "test".to_owned(),
    };
    let name = AgentName::new("Claude Code").unwrap();
    store
        .agents()
        .create(name, Rights::default(), mark)
        .await
        .unwrap();
    let settings = Settings {
        mcp_enabled: true,
        // Whatever is free: the test comes in through the helper.
        mcp_port: 0,
        ..Settings::default()
    };
    store.settings().put(&settings).await.unwrap();
    store.close().await.unwrap();
}

#[allow(
    clippy::disallowed_methods,
    reason = "it stands for the program of somebody else, which starts the helper by itself"
)]
fn helper(data: &Path, key: &str) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_hiddenpool-console"));
    command
        .args(["mcp", "--data-dir", data.to_str().unwrap()])
        .env("HIDDENPOOL_HEADLESS", "1")
        .env("HIDDENPOOL_MCP_KEY", key);
    command
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_wakes_the_program_and_works_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let_in(data).await;
    let client = ().serve(TokioChildProcess::new(helper(data, KEY)).unwrap()).await.unwrap();
    let list = CallToolRequestParams::new("stage_list");
    let told = client.call_tool(list).await.unwrap();
    assert_ne!(told.is_error, Some(true));

    let refused = helper(data, "hpmcp_wrong").output().await.unwrap();
    assert_eq!(refused.status.code(), Some(4));
    assert!(says(
        &String::from_utf8_lossy(&refused.stderr),
        "mcp.unknown_key"
    ));
    assert!(
        refused.stdout.is_empty(),
        "the output belongs to the protocol"
    );

    let quit = [
        "--data-dir",
        data.to_str().unwrap(),
        "cli",
        "app_quit",
        "--wait",
    ];
    assert_eq!(run_hiddenpool(&quit).code, 0);
    // The helper leaves with the program, though its input is still open.
    let left = tokio::time::timeout(Duration::from_secs(10), client.waiting()).await;
    assert!(left.is_ok(), "the helper stays without the program");
    let since = Instant::now();
    while std::fs::remove_file(data.join("instance.lock")).is_err() {
        assert!(
            since.elapsed() < Duration::from_secs(10),
            "the program does not end"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[test]
fn the_helper_says_what_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let out = run_console(&["--data-dir", dir.path().to_str().unwrap(), "mcp"]);
    assert_eq!((out.code, out.stdout.as_str()), (2, ""));
    assert!(says(&out.stderr, "mcp.no_key"), "{out:?}");
}

/// Agents may be switched on all the same: whoever reads that has to know what to do.
#[tokio::test]
async fn a_program_that_does_not_run_is_not_one_without_agents() {
    let dir = tempfile::tempdir().unwrap();
    let settings = "[mcp]\nstart_app_for_stdio = false\n";
    std::fs::write(dir.path().join("settings.toml"), settings).unwrap();
    for data in [dir.path(), &dir.path().join("moved")] {
        let out = helper(data, KEY).output().await.unwrap();
        let told = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(5), "{told}");
        assert!(says(&told, "mcp.not_running"), "{told}");
    }
}
