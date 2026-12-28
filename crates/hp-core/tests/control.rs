#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::{TestCore, test_core};
use hp_core::ControlServer;
use hp_domain::id::RequestId;
use hp_ipc::control::{Hello, LONGEST_FRAME};
use hp_ipc::{IpcError, RpcClient, RpcError};
use hp_platform::pipe::{ClientEnd, PipeClient, pipe_name};
use serde_json::{Value, json};

const CALL: Duration = Duration::from_secs(5);

struct Fixture {
    core: TestCore,
    name: String,
    server: ControlServer,
    activations: Arc<AtomicUsize>,
}

async fn core_with_control_server() -> Fixture {
    let core = test_core().await;
    let random = RequestId::new().0.simple().to_string();
    let name = pipe_name(&random[16..], "ctl");
    let activations = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&activations);
    let server = ControlServer::spawn(
        core.core.clone(),
        &name,
        Box::new(move |_argv| {
            seen.fetch_add(1, Ordering::SeqCst);
        }),
    )
    .unwrap();
    Fixture {
        core,
        name,
        server,
        activations,
    }
}

async fn raw_client(name: &str) -> RpcClient<ClientEnd> {
    RpcClient::new(
        PipeClient::connect(name, CALL).await.unwrap(),
        LONGEST_FRAME,
    )
}

async fn control_client(name: &str) -> RpcClient<ClientEnd> {
    let client = raw_client(name).await;
    let reply = client
        .call("hello", json!(Hello::current("test")), CALL)
        .await
        .unwrap();
    assert_eq!(reply["proto"], "hp.control");
    client
}

fn rpc_code(error: &IpcError) -> Option<i32> {
    match error {
        IpcError::Rpc(error) => Some(error.code),
        _ => None,
    }
}

#[tokio::test]
async fn cli_dispatch_over_pipe_returns_reply() {
    let f = core_with_control_server().await;
    let c = control_client(&f.name).await;
    let v = c
        .call(
            "bus.dispatch",
            json!({"name":"settings_general_get","params":{},"request_id":RequestId::new(),"yes":false}),
            CALL,
        )
        .await
        .unwrap();
    assert!(v["Done"]["db"].is_object());
}

/// The frames of the network processes are shorter, and lists of profiles do not fit into them.
#[tokio::test]
async fn long_lists_and_long_texts_go_through() {
    let f = core_with_control_server().await;
    let c = control_client(&f.name).await;
    let call = async |name: &str, params: Value| {
        let dispatch = json!({ "name": name, "params": params, "request_id": RequestId::new(),
            "yes": false });
        c.call("bus.dispatch", dispatch, CALL).await
    };
    let note = "\u{1f98a}".repeat(4000);
    let new = json!({ "name": "Shop", "engine": "aliasmode", "count": 80, "note": note });
    let made = call("profile_create", new).await.unwrap();
    assert_eq!(made["Done"]["profiles"].as_array().unwrap().len(), 80);
    let list = call("profile_list", json!({})).await.unwrap();
    assert!(list.to_string().len() > 1 << 20);
    let long = json!({ "query": "a ".repeat(1 << 20) });
    let found = call("profile_list", long).await;
    assert!(
        !matches!(found, Err(IpcError::Closed | IpcError::Protocol(_))),
        "{found:?}"
    );
    call("group_list", json!({})).await.unwrap();
}

#[tokio::test]
async fn method_before_hello_is_rejected() {
    let f = core_with_control_server().await;
    let err = raw_client(&f.name)
        .await
        .call("bus.list", json!({}), CALL)
        .await
        .unwrap_err();
    assert_eq!(rpc_code(&err), Some(-32008));
}

#[tokio::test]
async fn hello_with_another_major_is_incompatible() {
    let f = core_with_control_server().await;
    let client = raw_client(&f.name).await;
    let mut hello = Hello::current("test");
    hello.major += 1;
    let err = client.call("hello", json!(hello), CALL).await.unwrap_err();
    assert_eq!(rpc_code(&err), Some(-32006));
}

#[tokio::test(start_paused = true)]
async fn silent_client_is_dropped_after_five_seconds() {
    let f = core_with_control_server().await;
    let client = raw_client(&f.name).await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    let err = client
        .call(
            "hello",
            json!(Hello::current("test")),
            Duration::from_secs(1),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, IpcError::Closed | IpcError::Io(_)), "{err:?}");
}

#[tokio::test]
async fn bus_list_hides_nothing_in_m1_and_names_commands() {
    let f = core_with_control_server().await;
    let c = control_client(&f.name).await;
    let v = c.call("bus.list", json!({}), CALL).await.unwrap();
    let names: Vec<&str> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    assert!(names.contains(&"settings_general_set") && names.contains(&"app_quit"));
}

#[tokio::test]
async fn unknown_command_comes_back_as_command_error() {
    let f = core_with_control_server().await;
    let c = control_client(&f.name).await;
    let err = c
        .call(
            "bus.dispatch",
            json!({"name":"nope_nope","params":{},"request_id":RequestId::new(),"yes":false}),
            CALL,
        )
        .await
        .unwrap_err();
    let IpcError::Rpc(rpc) = err else {
        panic!("expected an rpc error");
    };
    let command_error = rpc.as_command_error().unwrap();
    assert_eq!(
        command_error.code,
        hp_domain::error::ErrorCode::ValidationError
    );
}

#[tokio::test]
async fn app_activate_calls_the_handler() {
    let f = core_with_control_server().await;
    let c = control_client(&f.name).await;
    let v = c
        .call("app.activate", json!({"argv": ["--background"]}), CALL)
        .await
        .unwrap();
    assert_eq!(v, json!({}));
    assert_eq!(f.activations.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn unknown_method_and_bad_params_are_rpc_errors() {
    let f = core_with_control_server().await;
    let c = control_client(&f.name).await;
    let err = c.call("nope", json!({}), CALL).await.unwrap_err();
    assert_eq!(rpc_code(&err), Some(RpcError::METHOD_NOT_FOUND));
    let err = c
        .call("bus.wait", json!({"op_id": 5}), CALL)
        .await
        .unwrap_err();
    assert_eq!(rpc_code(&err), Some(RpcError::INVALID_PARAMS));
}

#[tokio::test]
async fn app_quit_over_pipe_is_answered_after_the_shutdown_signal() {
    let f = core_with_control_server().await;
    let c = control_client(&f.name).await;
    let started = c
        .call(
            "bus.dispatch",
            json!({"name":"app_quit","params":{},"request_id":RequestId::new(),"yes":false}),
            CALL,
        )
        .await
        .unwrap();
    let op_id = started["Started"]["op_id"].clone();
    let outcome = c
        .call(
            "bus.wait",
            json!({"op_id": op_id, "timeout_ms": 5000}),
            CALL,
        )
        .await
        .unwrap();
    assert!(outcome["Succeeded"].is_object(), "{outcome}");
    assert!(f.core.shutdown_signal().is_triggered());
    // Graceful stop: the open connection is drained, not cut.
    drop(c);
    f.server.shutdown(Duration::from_secs(2)).await;
}

/// A log sink the test can read back.
#[derive(Clone, Default)]
struct LogBuffer(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for LogBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuffer {
    type Writer = Self;

    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}

#[tokio::test]
async fn broken_framing_and_unreadable_json_are_logged_as_warnings_and_closed() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let log = LogBuffer::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(log.clone())
        .with_ansi(false)
        .finish();
    // The test runs on one thread, so the connection tasks see this subscriber too.
    let _guard = tracing::subscriber::set_default(subscriber);
    let f = core_with_control_server().await;

    let zero_length: &[u8] = &[0, 0, 0, 0];
    let not_json: &[u8] = &[0, 0, 0, 4, b'o', b'o', b'p', b's'];
    for bytes in [zero_length, not_json] {
        let mut pipe = PipeClient::connect(&f.name, CALL).await.unwrap();
        pipe.write_all(bytes).await.unwrap();
        let mut rest = Vec::new();
        let read = tokio::time::timeout(CALL, pipe.read_to_end(&mut rest)).await;
        assert!(read.is_ok(), "the server must close the connection");
    }
    let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(
        text.contains("WARN") && text.contains("broke the framing"),
        "{text}"
    );
    assert!(text.contains("unreadable message"), "{text}");
}
