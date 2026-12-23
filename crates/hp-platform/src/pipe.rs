//! Channels between the programs of one person, which nobody else on the computer can use
//! (01 §7.1): named pipes on Windows, sockets in a private folder on a Mac.

pub use crate::sys::system::pipe::{ClientEnd, PipeClient, PipeServer, ServerEnd, pipe_name};
