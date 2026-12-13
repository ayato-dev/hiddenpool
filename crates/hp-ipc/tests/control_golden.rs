#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use hp_ipc::control::{self, BusDispatch, BusWait, Hello};
use hp_ipc::rpc::{RpcRequest, RpcResponse};
use serde_json::Value;

fn read_golden(dir: &str, name: &str) -> String {
    let path = format!(
        "{}/tests/golden/{dir}/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn control_messages_match_golden_files() {
    for (name, value) in control::golden_examples() {
        let golden: Value = serde_json::from_str(&read_golden("control", name)).unwrap();
        assert_eq!(value, golden, "{name}");
    }
}

#[test]
fn golden_files_parse_back_into_typed_messages() {
    for (name, _) in control::golden_examples() {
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
            }
            "bus_wait" => {
                let _: BusWait = serde_json::from_value(request.params).unwrap();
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
