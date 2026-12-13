//! Schema of the `hp.control` channel served by the app and used by `hiddenpool cli` and a
//! second launch (01 §7.8). Both directions use the shared JSON-RPC framing; there is no
//! session key because the OS admits only the current user to the pipe.

use hp_domain::command::{OperationOutcome, Reply};
use hp_domain::error::CommandError;
use hp_domain::id::{OperationId, RequestId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::rpc::RpcError;

pub const PROTO: &str = "hp.control";
pub const MAJOR: u32 = 1;
pub const MINOR: u32 = 0;

pub const HELLO: &str = "hello";
pub const APP_ACTIVATE: &str = "app.activate";
pub const BUS_LIST: &str = "bus.list";
pub const BUS_DISPATCH: &str = "bus.dispatch";
pub const BUS_WAIT: &str = "bus.wait";

/// JSON-RPC error code that carries a [`CommandError`] in `data`.
pub const COMMAND_FAILED: i32 = -32010;

/// Parameters of `hello` and its result: the protocol name, version and the app version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub proto: String,
    pub major: u32,
    pub minor: u32,
    pub app_version: String,
}

impl Hello {
    #[must_use]
    pub fn current(app_version: &str) -> Self {
        Self {
            proto: PROTO.to_owned(),
            major: MAJOR,
            minor: MINOR,
            app_version: app_version.to_owned(),
        }
    }

    /// Majors must match; minors only add optional fields and methods.
    #[must_use]
    pub fn is_compatible(&self) -> bool {
        self.proto == PROTO && self.major == MAJOR
    }
}

/// `app.activate`: a second launch asks the first to show its window. Result: `{}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppActivate {
    pub argv: Vec<String>,
}

/// `bus.list` has no parameters; the result is [`BusListResult`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusList {}

/// Names of the commands a CLI caller may use (`ui_only` ones are left out).
pub type BusListResult = Vec<String>;

/// `bus.dispatch` runs one command as `Caller::Cli`. The result is a [`Reply`]; a failed
/// command comes back as a JSON-RPC error with code [`COMMAND_FAILED`] and the
/// [`CommandError`] in `data`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BusDispatch {
    pub name: String,
    pub params: Value,
    pub request_id: RequestId,
    /// The `--yes` flag.
    pub yes: bool,
}

pub type BusDispatchResult = Reply;

/// `bus.wait`: block until an operation finishes or `timeout_ms` passes. A timeout comes back
/// as a [`CommandError`] with code `TIMEOUT`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusWait {
    pub op_id: OperationId,
    pub timeout_ms: u64,
}

pub type BusWaitResult = OperationOutcome;

impl RpcError {
    /// Wraps a failed command for the wire.
    #[must_use]
    pub fn command_failed(error: &CommandError) -> Self {
        Self {
            code: COMMAND_FAILED,
            message: error.to_string(),
            data: serde_json::to_value(error).ok(),
        }
    }

    /// The command error carried by this error, if it is a [`COMMAND_FAILED`] one.
    #[must_use]
    pub fn as_command_error(&self) -> Option<CommandError> {
        if self.code != COMMAND_FAILED {
            return None;
        }
        serde_json::from_value(self.data.clone()?).ok()
    }
}
