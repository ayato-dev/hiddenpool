//! Errors of the platform layer.

use hp_domain::error::{ErrorCode, HasErrorCode};

#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{call} failed: {message}")]
    Os { call: &'static str, message: String },
    #[error("the named pipe does not exist")]
    PipeNotFound,
}

impl HasErrorCode for PlatformError {
    fn code(&self) -> ErrorCode {
        ErrorCode::Internal
    }
}
