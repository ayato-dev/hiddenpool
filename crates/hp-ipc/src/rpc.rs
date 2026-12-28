//! JSON-RPC 2.0 messages and a multiplexing client (01 §7.3).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use serde::ser::SerializeMap as _;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite, WriteHalf};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_util::codec::{FramedRead, FramedWrite};

use crate::{FrameCodec, IpcError};

/// Requests in flight on one connection; more are answered `Busy` without being sent.
pub const MAX_IN_FLIGHT: usize = 64;

/// Every message says which version of the protocol it is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Version {
    #[serde(rename = "2.0")]
    Two,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub const METHOD_NOT_FOUND: i32 = -32601;
    pub const INVALID_PARAMS: i32 = -32602;
    pub const INTERNAL_ERROR: i32 = -32603;
    pub const INCOMPATIBLE_VERSION: i32 = -32006;
    pub const BUSY: i32 = -32007;
    /// Any method before `hello` (01 §7.3).
    pub const HANDSHAKE_REQUIRED: i32 = -32008;

    #[must_use]
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    #[must_use]
    pub fn busy() -> Self {
        Self::new(Self::BUSY, "too many requests in flight")
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "rpc error {}: {}", self.code, self.message)
    }
}

impl std::error::Error for RpcError {}

/// A request, or a notification when `id` is `None`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcRequest {
    jsonrpc: Version,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

impl RpcRequest {
    #[must_use]
    pub fn call(id: u64, method: &str, params: Value) -> Self {
        Self {
            jsonrpc: Version::Two,
            id: Some(id),
            method: method.to_owned(),
            params,
        }
    }

    #[must_use]
    pub fn notification(method: &str, params: Value) -> Self {
        Self {
            jsonrpc: Version::Two,
            id: None,
            method: method.to_owned(),
            params,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "ResponseWire")]
pub struct RpcResponse {
    pub id: u64,
    pub result: Result<Value, RpcError>,
}

impl RpcResponse {
    #[must_use]
    pub fn ok(id: u64, result: Value) -> Self {
        Self {
            id,
            result: Ok(result),
        }
    }

    #[must_use]
    pub fn err(id: u64, error: RpcError) -> Self {
        Self {
            id,
            result: Err(error),
        }
    }
}

impl Serialize for RpcResponse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(3))?;
        map.serialize_entry("jsonrpc", &Version::Two)?;
        map.serialize_entry("id", &self.id)?;
        match &self.result {
            Ok(value) => map.serialize_entry("result", value)?,
            Err(error) => map.serialize_entry("error", error)?,
        }
        map.end()
    }
}

#[derive(Deserialize)]
struct ResponseWire {
    #[serde(rename = "jsonrpc")]
    _version: Version,
    id: u64,
    /// `None` for `"result": null` too.
    result: Option<Value>,
    error: Option<RpcError>,
}

impl TryFrom<ResponseWire> for RpcResponse {
    type Error = &'static str;

    fn try_from(wire: ResponseWire) -> Result<Self, Self::Error> {
        let result = match (wire.result, wire.error) {
            (Some(_), Some(_)) => return Err("both result and error are present"),
            (_, Some(error)) => Err(error),
            (value, None) => Ok(value.unwrap_or_default()),
        };
        Ok(Self {
            id: wire.id,
            result,
        })
    }
}

type Pending = Mutex<HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>>;

fn lock(
    pending: &Pending,
) -> std::sync::MutexGuard<'_, HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>> {
    // A poisoned map is still a valid map of senders.
    pending.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Client side of a JSON-RPC connection. Responses are matched to calls by id, so calls from
/// several tasks can overlap.
#[derive(Debug)]
pub struct RpcClient<T: AsyncRead + AsyncWrite + Send + 'static> {
    sink: tokio::sync::Mutex<FramedWrite<WriteHalf<T>, FrameCodec>>,
    pending: Arc<Pending>,
    next_id: AtomicU64,
    reader: JoinHandle<()>,
}

impl<T: AsyncRead + AsyncWrite + Send + 'static> RpcClient<T> {
    /// Starts the reader task; must run inside a tokio runtime.
    pub fn new(io: T, longest_frame: usize) -> Self {
        Self::with_notices(io, longest_frame).0
    }

    /// Also hands over what the server tells without being asked. The channel ends together
    /// with the connection.
    pub fn with_notices(
        io: T,
        longest_frame: usize,
    ) -> (Self, mpsc::UnboundedReceiver<RpcRequest>) {
        let codec = FrameCodec::new(longest_frame);
        let (tell, told) = mpsc::unbounded_channel();
        let (read, write) = tokio::io::split(io);
        let pending: Arc<Pending> = Arc::new(Mutex::new(HashMap::new()));
        let reader = tokio::spawn(read_responses(
            FramedRead::new(read, codec.clone()),
            Arc::clone(&pending),
            tell,
        ));
        let client = Self {
            sink: tokio::sync::Mutex::new(FramedWrite::new(write, codec)),
            pending,
            next_id: AtomicU64::new(1),
            reader,
        };
        (client, told)
    }

    pub async fn call(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, IpcError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = lock(&self.pending);
            if pending.len() >= MAX_IN_FLIGHT {
                return Err(IpcError::Rpc(RpcError::busy()));
            }
            pending.insert(id, tx);
        }
        let outcome =
            tokio::time::timeout(timeout, self.send_and_wait(id, method, params, rx)).await;
        match outcome {
            Ok(Ok(Ok(value))) => Ok(value),
            Ok(Ok(Err(error))) => Err(IpcError::Rpc(error)),
            Ok(Err(error)) => {
                lock(&self.pending).remove(&id);
                Err(error)
            }
            Err(_elapsed) => {
                lock(&self.pending).remove(&id);
                Err(IpcError::Timeout)
            }
        }
    }

    async fn send_and_wait(
        &self,
        id: u64,
        method: &str,
        params: Value,
        rx: oneshot::Receiver<Result<Value, RpcError>>,
    ) -> Result<Result<Value, RpcError>, IpcError> {
        let payload = serde_json::to_vec(&RpcRequest::call(id, method, params))
            .map_err(|e| IpcError::Protocol(e.to_string()))?;
        self.sink.lock().await.send(Bytes::from(payload)).await?;
        rx.await.map_err(|_| IpcError::Closed)
    }
}

impl<T: AsyncRead + AsyncWrite + Send + 'static> Drop for RpcClient<T> {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

async fn read_responses<R: AsyncRead + Unpin>(
    mut frames: FramedRead<R, FrameCodec>,
    pending: Arc<Pending>,
    tell: mpsc::UnboundedSender<RpcRequest>,
) {
    while let Some(frame) = frames.next().await {
        let Ok(frame) = frame else {
            tracing::warn!("closing a connection after a framing error");
            break;
        };
        match serde_json::from_slice::<RpcResponse>(&frame) {
            Ok(response) => {
                let sender = lock(&pending).remove(&response.id);
                if let Some(sender) = sender {
                    // The caller may have timed out and gone away.
                    let _ = sender.send(response.result);
                }
            }
            Err(error) => {
                if let Ok(notice) = serde_json::from_slice(&frame) {
                    // Nobody may be interested in notices.
                    let _ = tell.send(notice);
                } else {
                    tracing::debug!(%error, "ignoring an unreadable message");
                }
            }
        }
    }
    // Dropping the senders wakes every waiting caller with `Closed`.
    lock(&pending).clear();
}
