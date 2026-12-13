//! Framing, JSON-RPC 2.0 and the schema of the app control channel (`hp.control`).

pub mod control;
mod error;
pub mod frame;
pub mod rpc;

pub use error::IpcError;
pub use frame::FrameCodec;
pub use rpc::{RpcClient, RpcError, RpcRequest, RpcResponse};
