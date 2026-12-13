//! The server of the `-ctl` channel (01 §7.8): `hiddenpool cli` and a second launch talk to the
//! running application through it. Every command goes through the bus as `Caller::Cli`.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use hp_domain::command::registry::CommandName;
use hp_domain::command::{Caller, Command, CommandBus, Envelope};
use hp_ipc::control::{
    APP_ACTIVATE, AppActivate, BUS_DISPATCH, BUS_LIST, BUS_WAIT, BusDispatch, BusWait, HELLO, Hello,
};
use hp_ipc::rpc::MAX_IN_FLIGHT;
use hp_ipc::{FrameCodec, RpcError, RpcRequest, RpcResponse};
use hp_platform::pipe::PipeServer;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinHandle;
use tokio_util::codec::{FramedRead, FramedWrite};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::bus::Core;
use crate::error::CoreError;

/// A client that does not say `hello` within this time is dropped.
const HELLO_DEADLINE: Duration = Duration::from_secs(5);
const OUTGOING_QUEUE: usize = 64;
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

/// Called when a second launch asks the running application to show itself.
pub type ActivateHandler = Box<dyn Fn(Vec<String>) + Send + Sync>;

#[derive(Debug)]
pub struct ControlServer {
    stop: CancellationToken,
    connections: TaskTracker,
    acceptor: JoinHandle<()>,
}

struct Shared {
    core: Core,
    on_activate: ActivateHandler,
}

impl ControlServer {
    /// Takes the pipe name first, so a failure to bind is reported to the caller, then serves
    /// connections in the background.
    pub fn spawn(core: Core, name: &str, on_activate: ActivateHandler) -> Result<Self, CoreError> {
        let pipe = PipeServer::bind(name)?;
        let stop = CancellationToken::new();
        let connections = TaskTracker::new();
        let shared = Arc::new(Shared { core, on_activate });
        let acceptor = tokio::spawn(accept_loop(pipe, shared, stop.clone(), connections.clone()));
        Ok(Self {
            stop,
            connections,
            acceptor,
        })
    }

    /// Stops accepting and gives connections that are still talking `grace` to finish: the
    /// client of `app_quit --wait` is answered after the shutdown signal already fired.
    pub async fn shutdown(self, grace: Duration) {
        self.stop.cancel();
        let _ = self.acceptor.await;
        self.connections.close();
        if tokio::time::timeout(grace, self.connections.wait())
            .await
            .is_err()
        {
            tracing::warn!("control connections were still open at exit");
        }
    }
}

async fn accept_loop(
    mut pipe: PipeServer,
    shared: Arc<Shared>,
    stop: CancellationToken,
    connections: TaskTracker,
) {
    loop {
        let accepted = tokio::select! {
            () = stop.cancelled() => break,
            accepted = pipe.accept() => accepted,
        };
        match accepted {
            Ok(io) => {
                connections.spawn(serve(io, Arc::clone(&shared), connections.clone()));
            }
            Err(error) => {
                tracing::warn!(%error, "control channel accept failed");
                tokio::time::sleep(ACCEPT_RETRY).await;
            }
        }
    }
}

fn encode(response: &RpcResponse) -> Option<Bytes> {
    serde_json::to_vec(response).ok().map(Bytes::from)
}

fn parse_params<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params)
        .map_err(|e| RpcError::new(RpcError::INVALID_PARAMS, e.to_string()))
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|e| RpcError::new(RpcError::INTERNAL_ERROR, e.to_string()))
}

async fn serve<T>(io: T, shared: Arc<Shared>, tracker: TaskTracker)
where
    T: AsyncRead + AsyncWrite + Send + 'static,
{
    let (read, write) = tokio::io::split(io);
    let mut frames = FramedRead::new(read, FrameCodec::new());
    let (out, mut outbox) = mpsc::channel::<Bytes>(OUTGOING_QUEUE);
    let writer = tokio::spawn(async move {
        let mut sink = FramedWrite::new(write, FrameCodec::new());
        while let Some(frame) = outbox.recv().await {
            if sink.send(frame).await.is_err() {
                break;
            }
        }
    });
    let in_flight = Arc::new(Semaphore::new(MAX_IN_FLIGHT));
    let deadline = tokio::time::Instant::now() + HELLO_DEADLINE;
    let mut greeted = false;

    loop {
        let next = if greeted {
            frames.next().await
        } else {
            let Ok(next) = tokio::time::timeout_at(deadline, frames.next()).await else {
                tracing::debug!("control client sent no hello in time, closing");
                break;
            };
            next
        };
        let frame = match next {
            Some(Ok(frame)) => frame,
            Some(Err(e)) => {
                tracing::warn!(error = %e, "control client broke the framing, closing");
                break;
            }
            None => break,
        };
        let request = match serde_json::from_slice::<RpcRequest>(&frame) {
            Ok(request) => request,
            Err(e) => {
                tracing::warn!(error = %e, "control client sent an unreadable message, closing");
                break;
            }
        };
        // Notifications get no answer, and there are none in this protocol.
        let Some(id) = request.id else { continue };

        if !greeted {
            let result = if request.method == HELLO {
                hello(request.params)
            } else {
                Err(RpcError::new(
                    RpcError::HANDSHAKE_REQUIRED,
                    "send hello first",
                ))
            };
            greeted = result.is_ok() && request.method == HELLO;
            if let Some(bytes) = encode(&RpcResponse { id, result })
                && out.send(bytes).await.is_err()
            {
                break;
            }
            continue;
        }

        let Ok(permit) = Arc::clone(&in_flight).try_acquire_owned() else {
            if let Some(bytes) = encode(&RpcResponse::err(id, RpcError::busy())) {
                let _ = out.send(bytes).await;
            }
            continue;
        };
        let shared = Arc::clone(&shared);
        let out = out.clone();
        tracker.spawn(async move {
            let result = handle(&shared, request).await;
            if let Some(bytes) = encode(&RpcResponse { id, result }) {
                let _ = out.send(bytes).await;
            }
            drop(permit);
        });
    }
    drop(out);
    // Answers of requests that are still running go out before the writer stops.
    let _ = writer.await;
}

fn hello(params: Value) -> Result<Value, RpcError> {
    let theirs: Hello = parse_params(params)?;
    if !theirs.is_compatible() {
        return Err(RpcError::new(
            RpcError::INCOMPATIBLE_VERSION,
            format!(
                "protocol {} {}.x is not supported",
                theirs.proto, theirs.major
            ),
        ));
    }
    to_value(&Hello::current(env!("CARGO_PKG_VERSION")))
}

async fn handle(shared: &Shared, request: RpcRequest) -> Result<Value, RpcError> {
    match request.method.as_str() {
        HELLO => hello(request.params),
        APP_ACTIVATE => {
            let AppActivate { argv } = parse_params(request.params)?;
            (shared.on_activate)(argv);
            Ok(json!({}))
        }
        BUS_LIST => {
            let names: Vec<&str> = CommandName::visible_to(&Caller::Cli)
                .into_iter()
                .map(CommandName::as_str)
                .collect();
            to_value(&names)
        }
        BUS_DISPATCH => {
            let dispatch: BusDispatch = parse_params(request.params)?;
            let command = Command::from_json(&dispatch.name, dispatch.params, &Caller::Cli)
                .map_err(|e| RpcError::command_failed(&e))?;
            let envelope = Envelope {
                request_id: dispatch.request_id,
                caller: Caller::Cli,
                command,
                confirmed: dispatch.yes,
            };
            let reply = shared
                .core
                .dispatch(envelope)
                .await
                .map_err(|e| RpcError::command_failed(&e))?;
            to_value(&reply)
        }
        BUS_WAIT => {
            let wait: BusWait = parse_params(request.params)?;
            let outcome = shared
                .core
                .wait(wait.op_id, Duration::from_millis(wait.timeout_ms))
                .await
                .map_err(|e| RpcError::command_failed(&e))?;
            to_value(&outcome)
        }
        other => Err(RpcError::new(
            RpcError::METHOD_NOT_FOUND,
            format!("unknown method {other}"),
        )),
    }
}
