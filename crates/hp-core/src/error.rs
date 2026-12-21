//! Errors of the core and their mapping to the user-facing `CommandError`.

use std::fmt::Display;

use hp_domain::error::{CommandError, ErrorCode, HasErrorCode};
use hp_domain::settings::SettingsError;
use hp_platform::PlatformError;
use hp_store::StoreError;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("the core needs a running tokio runtime")]
    NoRuntime,
    #[error("the operation registry has stopped")]
    RegistryGone,
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Platform(#[from] PlatformError),
    #[error(transparent)]
    Settings(#[from] SettingsError),
    #[error("settings file {}: {source}", path.display())]
    SettingsFile {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    #[error("cannot encode settings.toml: {0}")]
    SettingsEncode(#[from] toml::ser::Error),
    #[error("cannot encode a reply: {0}")]
    Encode(#[from] serde_json::Error),
    #[error("a background task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
}

impl HasErrorCode for CoreError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::Store(e) => e.code(),
            Self::Settings(e) => e.code(),
            Self::SettingsFile { source, .. }
                if source.kind() == std::io::ErrorKind::StorageFull =>
            {
                ErrorCode::DiskFull
            }
            Self::SettingsFile { .. } => ErrorCode::StorageError,
            _ => ErrorCode::Internal,
        }
    }
}

/// Turns an internal failure into the error the caller sees. The cause goes to the log next to
/// the error id; only validation problems carry their text to the caller.
pub(crate) fn command_error<E: HasErrorCode + Display>(error: &E) -> CommandError {
    let code = error.code();
    let detail = error.to_string();
    let args: &[(&str, &str)] = if code == ErrorCode::ValidationError {
        &[("field", "params"), ("detail", detail.as_str())]
    } else {
        &[]
    };
    let command_error = CommandError::new(code, args.iter().copied());
    tracing::error!(
        error_id = %command_error.error_id,
        code = %code,
        cause = %detail,
        "command failed"
    );
    command_error
}
