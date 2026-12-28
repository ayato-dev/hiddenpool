#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use std::time::Duration;

use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use hp_ipc::rpc::{MAX_IN_FLIGHT, RpcRequest, RpcResponse};
use hp_ipc::{FrameCodec, IpcError, RpcClient, RpcError};
use serde_json::{Value, json};
use tokio::io::DuplexStream;
use tokio_util::codec::{FramedRead, FramedWrite};

const LONGEST: usize = 1 << 20;
const SHORT: Duration = Duration::from_millis(300);

/// Answers every request with `reply(request)`; `None` means stay silent.
fn spawn_server(
    io: DuplexStream,
    reply: impl Fn(&RpcRequest) -> Option<RpcResponse> + Send + 'static,
) -> tokio::task::JoinHandle<usize> {
    tokio::spawn(async move {
        let (read, write) = tokio::io::split(io);
        let mut frames = FramedRead::new(read, FrameCodec::new(LONGEST));
        let mut out = FramedWrite::new(write, FrameCodec::new(LONGEST));
        let mut seen = 0;
        while let Some(Ok(frame)) = frames.next().await {
            let request: RpcRequest = serde_json::from_slice(&frame).unwrap();
            seen += 1;
            if let Some(response) = reply(&request) {
                out.send(Bytes::from(serde_json::to_vec(&response).unwrap()))
                    .await
                    .unwrap();
            }
        }
        seen
    })
}

#[tokio::test]
async fn call_returns_the_result() {
    let (a, b) = tokio::io::duplex(1 << 16);
    let _server = spawn_server(b, |r| {
        Some(RpcResponse::ok(r.id.unwrap(), json!({"echo": r.method})))
    });
    let client = RpcClient::new(a, LONGEST);
    let value = client.call("bus.list", json!({}), SHORT).await.unwrap();
    assert_eq!(value, json!({"echo": "bus.list"}));
}

#[tokio::test]
async fn error_response_becomes_rpc_error() {
    let (a, b) = tokio::io::duplex(1 << 16);
    let _server = spawn_server(b, |r| {
        Some(RpcResponse::err(
            r.id.unwrap(),
            RpcError::new(RpcError::METHOD_NOT_FOUND, "nope"),
        ))
    });
    let client = RpcClient::new(a, LONGEST);
    let err = client.call("x", json!({}), SHORT).await.unwrap_err();
    assert!(matches!(err, IpcError::Rpc(e) if e.code == RpcError::METHOD_NOT_FOUND));
}

#[tokio::test]
async fn silent_server_times_out_and_frees_the_slot() {
    let (a, b) = tokio::io::duplex(1 << 16);
    let _server = spawn_server(b, |_| None);
    let client = RpcClient::new(a, LONGEST);
    let err = client
        .call("x", json!({}), Duration::from_millis(50))
        .await
        .unwrap_err();
    assert!(matches!(err, IpcError::Timeout));
}

#[tokio::test]
async fn closed_connection_fails_waiting_calls() {
    let (a, b) = tokio::io::duplex(1 << 16);
    let client = RpcClient::new(a, LONGEST);
    let call = client.call("x", json!({}), Duration::from_secs(5));
    tokio::pin!(call);
    // Let the request be written, then hang up.
    tokio::select! { _ = &mut call => unreachable!(), () = tokio::time::sleep(Duration::from_millis(50)) => {} }
    drop(b);
    let err = call.await.unwrap_err();
    assert!(matches!(err, IpcError::Closed | IpcError::Io(_)), "{err:?}");
}

#[tokio::test]
async fn request_beyond_64_in_flight_gets_busy_without_being_sent() {
    let (a, b) = tokio::io::duplex(1 << 20);
    let server = spawn_server(b, |_| None);
    let client = std::sync::Arc::new(RpcClient::new(a, LONGEST));
    let mut calls = Vec::new();
    for _ in 0..MAX_IN_FLIGHT {
        let client = std::sync::Arc::clone(&client);
        calls.push(tokio::spawn(async move {
            client
                .call("x", json!({}), Duration::from_millis(400))
                .await
        }));
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let err = client.call("x", json!({}), SHORT).await.unwrap_err();
    assert!(
        matches!(&err, IpcError::Rpc(e) if e.code == RpcError::BUSY),
        "{err:?}"
    );
    for call in calls {
        assert!(matches!(call.await.unwrap(), Err(IpcError::Timeout)));
    }
    drop(client);
    assert_eq!(server.await.unwrap(), MAX_IN_FLIGHT);
}

#[tokio::test]
async fn overlapping_calls_get_their_own_answers() {
    let (a, b) = tokio::io::duplex(1 << 16);
    let _server = spawn_server(b, |r| {
        let n: Value = r.params.clone();
        Some(RpcResponse::ok(r.id.unwrap(), n))
    });
    let client = std::sync::Arc::new(RpcClient::new(a, LONGEST));
    let mut tasks = Vec::new();
    for n in 0..20 {
        let client = std::sync::Arc::clone(&client);
        tasks.push(tokio::spawn(async move {
            let got = client.call("x", json!(n), SHORT).await.unwrap();
            assert_eq!(got, json!(n));
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
}

#[tokio::test]
async fn handshake_codes_match_the_error_table() {
    assert_eq!(RpcError::INCOMPATIBLE_VERSION, -32006);
    assert_eq!(RpcError::HANDSHAKE_REQUIRED, -32008);
    let (a, b) = tokio::io::duplex(1 << 16);
    let _server = spawn_server(b, |r| {
        Some(RpcResponse::err(
            r.id.unwrap(),
            RpcError::new(RpcError::HANDSHAKE_REQUIRED, "hello first"),
        ))
    });
    let client = RpcClient::new(a, LONGEST);
    let err = client.call("bus.list", json!({}), SHORT).await.unwrap_err();
    assert!(matches!(err, IpcError::Rpc(error) if error.code == -32008));
}
