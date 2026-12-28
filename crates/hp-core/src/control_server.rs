//! The server of the `-ctl` channel (01 §7.8): `hiddenpool cli` and a second launch talk to the
//! running application through it. Every command goes through the bus as `Caller::Cli`.

use std::sync::Arc;
use std::time::Duration;

use hp_domain::command::registry::CommandName;
use hp_domain::command::{Caller, Command, CommandBus, Envelope};
use hp_ipc::control::{
    APP_ACTIVATE, AppActivate, BUS_DISPATCH, BUS_LIST, BUS_WAIT, BusDispatch, BusWait, Hello,
};
use hp_ipc::server::{Service, parse_params, serve, to_value};
use hp_ipc::{RpcError, RpcRequest};
use hp_platform::pipe::PipeServer;
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::bus::Core;
use crate::error::CoreError;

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

impl Service for Shared {
    const LONGEST_FRAME: usize = hp_ipc::control::LONGEST_FRAME;

    fn hello(&self, params: Value) -> Result<Value, RpcError> {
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

    async fn handle(&self, request: RpcRequest) -> Result<Value, RpcError> {
        match request.method.as_str() {
            APP_ACTIVATE => {
                let AppActivate { argv } = parse_params(request.params)?;
                (self.on_activate)(argv);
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
                let reply = self
                    .core
                    .dispatch(envelope)
                    .await
                    .map_err(|e| RpcError::command_failed(&e))?;
                to_value(&reply)
            }
            BUS_WAIT => {
                let wait: BusWait = parse_params(request.params)?;
                let outcome = self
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
}
