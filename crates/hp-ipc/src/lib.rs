//! Framing, JSON-RPC 2.0 and the schemas of our two channels: the one of the application
//! (`hp.control`) and the one of its network processes (`hp.worker`).

pub mod control;
mod error;
pub mod frame;
pub mod rpc;
pub mod server;
pub mod worker;

pub use error::IpcError;
pub use frame::FrameCodec;
pub use rpc::{RpcClient, RpcError, RpcRequest, RpcResponse};
