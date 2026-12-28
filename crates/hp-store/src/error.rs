use std::fmt::Display;
use std::path::{Path, PathBuf};

use hp_crypto::CryptoError;
use hp_domain::profile::{MAX_STAGES, MAX_TAGS};
use hp_domain::route::tor::TorProblem;
use hp_domain::route::tunnel::TunnelProblem;
use hp_domain::route::xray::ServerProblem;
use hp_domain::route::{LONGEST_CHAIN, ProxyProblem, WayProblem};
use hp_domain::settings::SettingsError;
use hp_domain::{
    AgentId, ErrorCode, GroupId, HasErrorCode, ProfileId, RouteId, StageId, SubscriptionId,
};
use hp_platform::PlatformError;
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
    /// `BEGIN IMMEDIATE` or `COMMIT` failed. In WAL mode a full disk and a busy database show up
    /// exactly there, so the SQLite code is kept for the mapping to an error code.
    #[error("commit failed: {message}")]
    CommitFailed {
        code: Option<SqliteCode>,
        message: String,
    },
    #[error("a store task failed: {0}")]
    Task(String),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Migration(#[from] rusqlite_migration::Error),
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot start the store writer thread: {0}")]
    WriterThread(std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Settings(#[from] SettingsError),
    /// A stored value breaks a rule of the domain.
    #[error("a row of `{table}` cannot be read: {reason}")]
    BadRow { table: &'static str, reason: String },
    #[error("profile {0} does not exist")]
    ProfileNotFound(ProfileId),
    #[error("profile {0} is in the bin")]
    ProfileInTrash(ProfileId),
    /// Its password has not been given.
    #[error("profile {0} is locked")]
    Locked(ProfileId),
    #[error("agent {0} does not exist")]
    AgentNotFound(AgentId),
    #[error("group {0} does not exist")]
    GroupNotFound(GroupId),
    #[error("stage {0} does not exist")]
    StageNotFound(StageId),
    #[error("the name `{0}` is taken")]
    NameTaken(String),
    #[error("there may be at most {MAX_STAGES} stages")]
    TooManyStages,
    /// One that is there already, or a new one.
    #[error("a profile may have at most {MAX_TAGS} tags")]
    TooManyTags(Option<ProfileId>),
    #[error("a persistent profile cannot become disposable")]
    KindIsFinal,
    #[error("this fingerprint is not in the history any more")]
    HistoryGone,
    #[error("there is no such preset any more")]
    PresetGone,
    #[error("route {0} does not exist")]
    RouteNotFound(RouteId),
    #[error("there is no subscription {0}")]
    SubscriptionNotFound(SubscriptionId),
    #[error("no extension {0}")]
    ExtensionNotFound(hp_domain::ExtensionId),
    #[error("no set of extensions {0}")]
    ExtensionSetNotFound(hp_domain::ExtensionSetId),
    #[error("{profiles} profiles and {chains} chains use this route")]
    RouteInUse { profiles: usize, chains: usize },
    #[error("the program itself goes online through this proxy")]
    ProgramGoesThrough,
    #[error("the direct way cannot be changed")]
    RouteIsBuiltIn,
    #[error("this copy of the database is not there any more")]
    CopyGone,
    #[error("a chain is two to {LONGEST_CHAIN} different proxies")]
    BadChain,
    #[error(transparent)]
    Way(#[from] WayProblem),
    #[error("the password of route {0} is lost")]
    PasswordLost(RouteId),
    /// Another computer, a new Windows, or somebody has removed the key.
    #[error("the key to the secrets is missing")]
    VaultKeyMissing,
    #[error("the keychain of the system does not answer: {0}")]
    Keychain(#[from] PlatformError),
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

impl StoreError {
    /// For `map_err`: an I/O failure that names the file or folder it happened on.
    pub(crate) fn io_at(path: &Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.to_path_buf();
        move |source| Self::Io { path, source }
    }

    pub(crate) fn bad_row(table: &'static str, reason: impl Display) -> Self {
        Self::BadRow {
            table,
            reason: reason.to_string(),
        }
    }
}

fn sqlite_code(code: SqliteCode) -> ErrorCode {
    match code {
        SqliteCode::DiskFull => ErrorCode::DiskFull,
        SqliteCode::DatabaseBusy | SqliteCode::DatabaseLocked => ErrorCode::Busy,
        _ => ErrorCode::StorageError,
    }
}

fn reason_of(problem: WayProblem) -> &'static str {
    match problem {
        WayProblem::Proxy(problem) => match problem {
            ProxyProblem::Login => "proxy_login",
            ProxyProblem::LoginNotUsed => "proxy_login_not_used",
            ProxyProblem::Password => "proxy_password",
            ProxyProblem::PasswordNotUsed => "proxy_password_not_used",
            ProxyProblem::PasswordMissing => "proxy_password_missing",
            ProxyProblem::Key(_) => "proxy_key",
        },
        WayProblem::Tunnel(TunnelProblem::Key) | WayProblem::Server(ServerProblem::Key) => {
            "vpn_key"
        }
        WayProblem::Tunnel(_) | WayProblem::Server(_) => "vpn_settings",
        WayProblem::Tor(TorProblem::Country) => "tor_country",
        WayProblem::Tor(TorProblem::Bridge) => "tor_bridge",
        WayProblem::Tor(TorProblem::NoBridges) => "tor_no_bridges",
    }
}

impl HasErrorCode for StoreError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::Sqlite(rusqlite::Error::SqliteFailure(failure, _)) => sqlite_code(failure.code),
            Self::CommitFailed {
                code: Some(code), ..
            } => sqlite_code(*code),
            Self::Settings(_)
            | Self::NameTaken(_)
            | Self::TooManyStages
            | Self::TooManyTags(_)
            | Self::KindIsFinal
            | Self::RouteIsBuiltIn
            | Self::BadChain
            | Self::Way(_)
            | Self::HistoryGone
            | Self::PresetGone
            | Self::CopyGone => ErrorCode::ValidationError,
            Self::ProfileNotFound(_) => ErrorCode::ProfileNotFound,
            Self::ProfileInTrash(_) => ErrorCode::ProfileInTrash,
            Self::Locked(_) => ErrorCode::ProfileLocked,
            Self::AgentNotFound(_) => ErrorCode::AgentNotFound,
            Self::GroupNotFound(_) => ErrorCode::GroupNotFound,
            Self::StageNotFound(_) => ErrorCode::StageNotFound,
            Self::RouteNotFound(_) | Self::SubscriptionNotFound(_) => ErrorCode::RouteNotFound,
            Self::ExtensionNotFound(_) | Self::ExtensionSetNotFound(_) => {
                ErrorCode::ExtensionNotFound
            }
            Self::RouteInUse { .. } | Self::ProgramGoesThrough => ErrorCode::RouteInUse,
            Self::PasswordLost(_) | Self::VaultKeyMissing | Self::Keychain(_) | Self::Crypto(_) => {
                ErrorCode::VaultLocked
            }
            _ => ErrorCode::StorageError,
        }
    }

    fn reason(&self) -> Option<&'static str> {
        match self {
            Self::NameTaken(_) => Some("name_taken"),
            Self::TooManyStages => Some("too_many_stages"),
            Self::TooManyTags(_) => Some("too_many_tags"),
            Self::KindIsFinal => Some("kind_is_final"),
            Self::HistoryGone => Some("history_gone"),
            Self::PresetGone => Some("preset_gone"),
            Self::BadChain => Some("bad_chain"),
            Self::Way(problem) => Some(reason_of(*problem)),
            Self::ProgramGoesThrough => Some("program_goes_through"),
            _ => None,
        }
    }

    fn profile(&self) -> Option<ProfileId> {
        match self {
            Self::ProfileNotFound(id) | Self::ProfileInTrash(id) | Self::Locked(id) => Some(*id),
            Self::TooManyTags(whose) => *whose,
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_failures_keep_disk_full_and_busy() {
        let failed = |code| StoreError::CommitFailed {
            code,
            message: String::new(),
        };
        assert_eq!(
            failed(Some(SqliteCode::DiskFull)).code(),
            ErrorCode::DiskFull
        );
        assert_eq!(
            failed(Some(SqliteCode::DatabaseBusy)).code(),
            ErrorCode::Busy
        );
        assert_eq!(
            failed(Some(SqliteCode::DatabaseLocked)).code(),
            ErrorCode::Busy
        );
        assert_eq!(
            failed(Some(SqliteCode::SystemIoFailure)).code(),
            ErrorCode::StorageError
        );
        assert_eq!(failed(None).code(), ErrorCode::StorageError);
    }
}
