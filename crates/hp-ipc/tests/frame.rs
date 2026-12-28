#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use hp_ipc::rpc::{RpcRequest, RpcResponse};
use hp_ipc::{FrameCodec, IpcError};
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio_util::codec::{FramedRead, FramedWrite};

const LONGEST: usize = 1 << 10;

async fn first_item(bytes: &[u8]) -> Option<Result<bytes::BytesMut, IpcError>> {
    let (mut a, b) = tokio::io::duplex(4 << 10);
    a.write_all(bytes).await.unwrap();
    drop(a);
    FramedRead::new(b, FrameCodec::new(LONGEST)).next().await
}

#[tokio::test]
async fn a_frame_longer_than_agreed_is_rejected() {
    let item = first_item(&(u32::try_from(LONGEST).unwrap() + 1).to_be_bytes()).await;
    assert!(matches!(item, Some(Err(IpcError::Protocol(_)))));
}

#[tokio::test]
async fn the_longest_frame_is_accepted() {
    let mut bytes = u32::try_from(LONGEST).unwrap().to_be_bytes().to_vec();
    bytes.extend(std::iter::repeat_n(b'a', LONGEST));
    let item = first_item(&bytes).await;
    assert!(matches!(item, Some(Ok(frame)) if frame.len() == LONGEST));
}

#[tokio::test]
async fn zero_length_frame_is_protocol_error() {
    let item = first_item(&0u32.to_be_bytes()).await;
    assert!(matches!(item, Some(Err(IpcError::Protocol(_)))));
}

#[tokio::test]
async fn invalid_utf8_is_protocol_error() {
    let mut bytes = 2u32.to_be_bytes().to_vec();
    bytes.extend([0xff, 0xfe]);
    let item = first_item(&bytes).await;
    assert!(matches!(item, Some(Err(IpcError::Protocol(_)))));
}

#[tokio::test]
async fn length_is_big_endian_and_round_trips() {
    let (a, b) = tokio::io::duplex(1024);
    let mut writer = FramedWrite::new(a, FrameCodec::new(LONGEST));
    writer.send(Bytes::from_static(b"{}")).await.unwrap();
    drop(writer);
    let mut raw = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut { b }, &mut raw)
        .await
        .unwrap();
    assert_eq!(raw, [0, 0, 0, 2, b'{', b'}']);
}

#[tokio::test]
async fn encoder_refuses_empty_and_oversized_frames() {
    let (a, _b) = tokio::io::duplex(64);
    let mut writer = FramedWrite::new(a, FrameCodec::new(LONGEST));
    assert!(writer.send(Bytes::new()).await.is_err());
    assert!(
        writer
            .send(Bytes::from(vec![b'x'; LONGEST + 1]))
            .await
            .is_err()
    );
}

#[test]
fn request_serializes_as_jsonrpc_2() {
    let r = RpcRequest::call(7, "bus.list", json!({}));
    assert_eq!(
        serde_json::to_value(&r).unwrap(),
        json!({"jsonrpc":"2.0","id":7,"method":"bus.list","params":{}})
    );
}

#[test]
fn notification_has_no_id() {
    let r = RpcRequest::notification("note", json!({}));
    assert_eq!(
        serde_json::to_value(&r).unwrap(),
        json!({"jsonrpc":"2.0","method":"note","params":{}})
    );
}

#[test]
fn responses_serialize_and_parse() {
    let ok = RpcResponse::ok(1, json!({"a": 1}));
    let value = serde_json::to_value(&ok).unwrap();
    assert_eq!(value, json!({"jsonrpc":"2.0","id":1,"result":{"a":1}}));
    assert_eq!(serde_json::from_value::<RpcResponse>(value).unwrap(), ok);

    let err: RpcResponse = serde_json::from_value(
        json!({"jsonrpc":"2.0","id":2,"error":{"code":-32007,"message":"busy"}}),
    )
    .unwrap();
    assert_eq!(err.result.unwrap_err().code, -32007);

    assert!(
        serde_json::from_value::<RpcResponse>(json!({"jsonrpc":"1.0","id":1,"result":1})).is_err()
    );
}
