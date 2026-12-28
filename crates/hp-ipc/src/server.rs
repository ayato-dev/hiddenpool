//! The server side of a JSON-RPC connection.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Semaphore, mpsc};
use tokio_util::codec::{FramedRead, FramedWrite};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::rpc::MAX_IN_FLIGHT;
use crate::{FrameCodec, RpcError, RpcRequest, RpcResponse};

pub const HELLO: &str = "hello";

/// A client that does not say `hello` within this time is dropped.
const HELLO_DEADLINE: Duration = Duration::from_secs(5);
const OUTGOING_QUEUE: usize = 64;

/// What a server does with requests.
pub trait Service: Send + Sync + 'static {
    /// See [`FrameCodec::new`].
    const LONGEST_FRAME: usize;

    /// Answers `hello`. An error keeps the client out.
    fn hello(&self, params: Value) -> Result<Value, RpcError>;

    fn handle(&self, request: RpcRequest) -> impl Future<Output = Result<Value, RpcError>> + Send;

    /// The client has said `hello` and may be told things from now on.
    fn greeted(&self, _client: &Notices) {}
}

/// Tells a client things it has not asked about.
#[derive(Debug, Clone)]
pub struct Notices {
    frames: mpsc::Sender<Bytes>,
    longest_frame: usize,
    /// Cancelled when the client hangs up, even if a long request of it is still at work.
    gone: CancellationToken,
}

impl Notices {
    /// `false` when the client is gone or does not keep up with what it is told, or when there
    /// is too much to tell at once.
    pub fn tell(&self, method: &str, params: Value) -> bool {
        let notice = RpcRequest::notification(method, params);
        let notice = frame(&notice, self.longest_frame);
        notice.is_some_and(|notice| self.frames.try_send(notice).is_ok())
    }

    #[must_use]
    pub fn is_gone(&self) -> bool {
        self.gone.is_cancelled() || self.frames.is_closed()
    }
}

pub fn parse_params<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params)
        .map_err(|e| RpcError::new(RpcError::INVALID_PARAMS, e.to_string()))
}

pub fn to_value<T: Serialize>(value: &T) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|e| RpcError::new(RpcError::INTERNAL_ERROR, e.to_string()))
}

/// `None`: it is longer than a frame may be.
fn frame(message: &impl Serialize, longest: usize) -> Option<Bytes> {
    let bytes = serde_json::to_vec(message).ok()?;
    (bytes.len() <= longest).then(|| bytes.into())
}

/// Whoever has asked hears why there is no answer instead of waiting for it.
fn encode<S: Service>(response: &RpcResponse) -> Option<Bytes> {
    let longest = S::LONGEST_FRAME;
    frame(response, longest).or_else(|| {
        tracing::error!("an answer is longer than a frame");
        let error = RpcError::new(RpcError::INTERNAL_ERROR, "the answer is too long");
        frame(&RpcResponse::err(response.id, error), longest)
    })
}

/// Serves one connection until it closes. Requests run on `tracker`, several at a time.
pub async fn serve<T, S>(io: T, service: Arc<S>, tracker: TaskTracker)
where
    T: AsyncRead + AsyncWrite + Send + 'static,
    S: Service,
{
    let (read, write) = tokio::io::split(io);
    let codec = FrameCodec::new(S::LONGEST_FRAME);
    let mut frames = FramedRead::new(read, codec.clone());
    let (out, mut outbox) = mpsc::channel::<Bytes>(OUTGOING_QUEUE);
    // Apart from the answers: whoever keeps `Notices` must not keep the connection.
    let (tell, mut told) = mpsc::channel::<Bytes>(OUTGOING_QUEUE);
    let writer = tokio::spawn(async move {
        let mut sink = FramedWrite::new(write, codec);
        loop {
            let frame = tokio::select! {
                answer = outbox.recv() => match answer {
                    Some(frame) => frame,
                    None => break,
                },
                Some(notice) = told.recv() => notice,
            };
            if sink.send(frame).await.is_err() {
                break;
            }
        }
    });
    let gone = CancellationToken::new();
    let in_flight = Arc::new(Semaphore::new(MAX_IN_FLIGHT));
    let deadline = tokio::time::Instant::now() + HELLO_DEADLINE;
    let mut greeted = false;

    loop {
        let next = if greeted {
            frames.next().await
        } else {
            let Ok(next) = tokio::time::timeout_at(deadline, frames.next()).await else {
                tracing::debug!("a client sent no hello in time, closing");
                break;
            };
            next
        };
        let frame = match next {
            Some(Ok(frame)) => frame,
            Some(Err(e)) => {
                tracing::warn!(error = %e, "a client broke the framing, closing");
                break;
            }
            None => break,
        };
        let request = match serde_json::from_slice::<RpcRequest>(&frame) {
            Ok(request) => request,
            Err(e) => {
                tracing::warn!(error = %e, "a client sent an unreadable message, closing");
                break;
            }
        };
        // Notifications get no answer, and clients send none.
        let Some(id) = request.id else { continue };

        if !greeted {
            let result = if request.method == HELLO {
                service.hello(request.params)
            } else {
                Err(RpcError::new(
                    RpcError::HANDSHAKE_REQUIRED,
                    "send hello first",
                ))
            };
            greeted = result.is_ok();
            if let Some(bytes) = encode::<S>(&RpcResponse { id, result })
                && out.send(bytes).await.is_err()
            {
                break;
            }
            if greeted {
                service.greeted(&Notices {
                    frames: tell.clone(),
                    longest_frame: S::LONGEST_FRAME,
                    gone: gone.clone(),
                });
            }
            continue;
        }

        let Ok(permit) = Arc::clone(&in_flight).try_acquire_owned() else {
            if let Some(bytes) = encode::<S>(&RpcResponse::err(id, RpcError::busy())) {
                let _ = out.send(bytes).await;
            }
            continue;
        };
        let service = Arc::clone(&service);
        let out = out.clone();
        tracker.spawn(async move {
            let result = if request.method == HELLO {
                service.hello(request.params)
            } else {
                service.handle(request).await
            };
            if let Some(bytes) = encode::<S>(&RpcResponse { id, result }) {
                let _ = out.send(bytes).await;
            }
            drop(permit);
        });
    }
    drop(out);
    gone.cancel();
    // Answers of requests that are still running go out before the writer stops.
    let _ = writer.await;
}
