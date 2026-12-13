use std::path::PathBuf;

use hp_domain::settings::SettingsError;
use hp_domain::{ErrorCode, HasErrorCode};
use rusqlite::ErrorCode as SqliteCode;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{} is not a HiddenPool database", .0.display())]
    ForeignFile(PathBuf),
    #[error("the database is corrupted: {0}")]
    Corrupted(String),
    #[error("the database schema {found} is newer than the known schema {known}")]
    NewerSchema { found: i64, known: i64 },
    #[error("the store writer has stopped")]
    WriterGone,
    #[error("the store is closed")]
    Closed,
    #[error("commit failed: {0}")]
    CommitFailed(String),
    #[error("a store task failed: {0}")]
    Task(String),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Migration(#[from] rusqlite_migration::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

impl HasErrorCode for StoreError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::Sqlite(rusqlite::Error::SqliteFailure(failure, _)) => match failure.code {
                SqliteCode::DiskFull => ErrorCode::DiskFull,
                SqliteCode::DatabaseBusy | SqliteCode::DatabaseLocked => ErrorCode::Busy,
                _ => ErrorCode::StorageError,
            },
            Self::Settings(_) => ErrorCode::ValidationError,
            _ => ErrorCode::StorageError,
        }
    }
}
