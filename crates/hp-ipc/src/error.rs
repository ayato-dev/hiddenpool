//! Errors of the IPC layer.

use hp_domain::error::{ErrorCode, HasErrorCode};

use crate::rpc::RpcError;

#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    /// A frame or message that breaks the wire format; the connection must be closed.
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("the call timed out")]
    Timeout,
    #[error("the connection is closed")]
    Closed,
    /// The peer answered with a JSON-RPC error.
    #[error("{0}")]
    Rpc(RpcError),
}

impl IpcError {
    /// The JSON-RPC code when the peer answered with an error.
    #[must_use]
    pub fn rpc_code(&self) -> Option<i32> {
        match self {
            Self::Rpc(e) => Some(e.code),
            _ => None,
        }
    }
}

impl HasErrorCode for IpcError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::Timeout => ErrorCode::Timeout,
            Self::Rpc(e) if e.code == RpcError::BUSY => ErrorCode::Busy,
            _ => ErrorCode::Internal,
        }
    }
}
