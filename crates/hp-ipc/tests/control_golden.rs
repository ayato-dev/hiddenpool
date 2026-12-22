#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use hp_domain::command::{OperationOutcome, OperationRef, Reply};
use hp_domain::error::{CommandError, ErrorCode};
use hp_ipc::control::{
    self, AppActivate, BusDispatch, BusDispatchResult, BusList, BusWait, BusWaitResult, Hello,
};
use hp_ipc::rpc::{RpcError, RpcRequest, RpcResponse};
use serde::Serialize;
use serde_json::{Value, json};

fn to_value<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap()
}

/// One request/response pair per method, as they appear on the wire. The responses are built
/// from the typed values, so a change of their serde form changes the golden files.
/// `UPDATE_GOLDEN=1 cargo test -p hp-ipc` rewrites the files.
fn golden_examples() -> Vec<(&'static str, Value)> {
    let request_id = "0194f0c0-0000-7000-8000-000000000001";
    let op_id = "0194f0c0-0000-7000-8000-000000000002";
    let command_error: CommandError = serde_json::from_value(json!({
        "code": "CONFIRMATION_REQUIRED",
        "message": {"key": "errors.CONFIRMATION_REQUIRED", "args": {"command": "app_quit"}},
        "error_id": "ABCD2345",
        "retryable": false
    }))
    .unwrap();

    let pair = |request: &RpcRequest, response: &RpcResponse| json!({"request": to_value(request), "response": to_value(response)});
    let dispatch = BusDispatch {
        name: "settings_general_set".to_owned(),
        params: json!({"file": {"log": {"level": "debug"}}}),
        request_id: request_id.parse().unwrap(),
        yes: false,
    };
    let wait = BusWait {
        op_id: op_id.parse().unwrap(),
        timeout_ms: 30_000,
    };
    let done: BusDispatchResult = Reply::Done(json!({"revision": 1}));
    let started: BusDispatchResult = Reply::Started(OperationRef {
        op_id: op_id.parse().unwrap(),
        already_running: false,
    });
    let mut dispatch_example = pair(
        &RpcRequest::call(3, control::BUS_DISPATCH, to_value(&dispatch)),
        &RpcResponse::ok(3, to_value(&done)),
    );
    dispatch_example["started_response"] = to_value(&RpcResponse::ok(3, to_value(&started)));
    dispatch_example["error_response"] = to_value(&RpcResponse::err(
        3,
        RpcError::command_failed(&command_error),
    ));
    let succeeded: BusWaitResult = OperationOutcome::Succeeded(json!({}));
    let busy: CommandError = serde_json::from_value(json!({
        "code": "BUSY",
        "message": {"key": "errors.BUSY", "args": {}},
        "error_id": "WXYZ2345",
        "retryable": true
    }))
    .unwrap();
    let failed: BusWaitResult = OperationOutcome::Failed(busy);
    let cancelled: BusWaitResult = OperationOutcome::Cancelled;
    let mut wait_example = pair(
        &RpcRequest::call(5, control::BUS_WAIT, to_value(&wait)),
        &RpcResponse::ok(5, to_value(&succeeded)),
    );
    wait_example["failed_response"] = to_value(&RpcResponse::ok(5, to_value(&failed)));
    wait_example["cancelled_response"] = to_value(&RpcResponse::ok(5, to_value(&cancelled)));

    vec![
        (
            "hello",
            pair(
                &RpcRequest::call(1, hp_ipc::server::HELLO, to_value(&Hello::current("0.1.0"))),
                &RpcResponse::ok(1, to_value(&Hello::current("0.1.0"))),
            ),
        ),
        (
            "app_activate",
            pair(
                &RpcRequest::call(
                    2,
                    control::APP_ACTIVATE,
                    to_value(&AppActivate {
                        argv: vec!["--background".to_owned()],
                    }),
                ),
                &RpcResponse::ok(2, json!({})),
            ),
        ),
        (
            "bus_list",
            pair(
                &RpcRequest::call(4, control::BUS_LIST, to_value(&BusList {})),
                &RpcResponse::ok(4, json!(["settings_general_get", "settings_general_set"])),
            ),
        ),
        ("bus_dispatch", dispatch_example),
        ("bus_wait", wait_example),
    ]
}

fn read_golden(dir: &str, name: &str) -> String {
    let path = format!(
        "{}/tests/golden/{dir}/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn control_messages_match_golden_files() {
    for (name, value) in golden_examples() {
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            let path = format!(
                "{}/tests/golden/control/{name}.json",
                env!("CARGO_MANIFEST_DIR")
            );
            let text = serde_json::to_string_pretty(&value).unwrap();
            std::fs::write(path, format!("{text}\n")).unwrap();
        }
        let golden: Value = serde_json::from_str(&read_golden("control", name)).unwrap();
        assert_eq!(value, golden, "{name}");
    }
}

#[test]
fn golden_files_parse_back_into_typed_messages() {
    for (name, _) in golden_examples() {
        let golden: Value = serde_json::from_str(&read_golden("control", name)).unwrap();
        let request: RpcRequest = serde_json::from_value(golden["request"].clone()).unwrap();
        let response: RpcResponse = serde_json::from_value(golden["response"].clone()).unwrap();
        assert_eq!(request.id, Some(response.id), "{name}");
        match name {
            "hello" => {
                let hello: Hello = serde_json::from_value(request.params).unwrap();
                assert!(hello.is_compatible());
            }
            "bus_dispatch" => {
                let call: BusDispatch = serde_json::from_value(request.params).unwrap();
                assert_eq!(call.name, "settings_general_set");
                let failed: RpcResponse =
                    serde_json::from_value(golden["error_response"].clone()).unwrap();
                let error = failed.result.unwrap_err();
                let command_error = error.as_command_error().unwrap();
                assert_eq!(command_error.error_id.0, "ABCD2345");
                let done: BusDispatchResult =
                    serde_json::from_value(response.result.unwrap()).unwrap();
                assert_eq!(done, Reply::Done(json!({"revision": 1})));
                let started: RpcResponse =
                    serde_json::from_value(golden["started_response"].clone()).unwrap();
                assert!(matches!(
                    serde_json::from_value::<BusDispatchResult>(started.result.unwrap()).unwrap(),
                    Reply::Started(OperationRef {
                        already_running: false,
                        ..
                    })
                ));
            }
            "bus_wait" => {
                let _: BusWait = serde_json::from_value(request.params).unwrap();
                let outcome = |key: &str| -> BusWaitResult {
                    let response: RpcResponse =
                        serde_json::from_value(golden[key].clone()).unwrap();
                    serde_json::from_value(response.result.unwrap()).unwrap()
                };
                let succeeded: BusWaitResult =
                    serde_json::from_value(response.result.unwrap()).unwrap();
                assert_eq!(succeeded, OperationOutcome::Succeeded(json!({})));
                assert!(matches!(
                    outcome("failed_response"),
                    OperationOutcome::Failed(e) if e.code == ErrorCode::Busy
                ));
                assert_eq!(outcome("cancelled_response"), OperationOutcome::Cancelled);
            }
            _ => {}
        }
    }
}

#[test]
fn incompatible_major_is_detected() {
    let mut hello = Hello::current("9.9.9");
    hello.major += 1;
    assert!(!hello.is_compatible());
    hello.major = control::MAJOR;
    hello.minor += 5;
    assert!(hello.is_compatible());
}
