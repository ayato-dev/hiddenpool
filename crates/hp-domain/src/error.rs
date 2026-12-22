//! User-facing error codes and the error returned by every command.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::ErrorId;

/// Stable error codes (01 §11.2). Later milestones extend the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    ValidationError,
    Busy,
    QueueFull,
    Cancelled,
    Timeout,
    StorageError,
    DiskFull,
    ConfirmationRequired,
    /// An agent wants more than the person lets it.
    NotAllowed,
    AppNotRunning,
    ProfileNotFound,
    ProfileInTrash,
    ProfileLocked,
    GroupNotFound,
    StageNotFound,
    /// This can be done only while the profile is closed.
    ProfileRunning,
    EngineNotInstalled,
    /// A version of a browser that profiles or a running program need.
    EngineInUse,
    RouteNotFound,
    /// Profiles or chains go through it.
    RouteInUse,
    ExtensionNotFound,
    /// The passwords of proxies cannot be read or written.
    VaultLocked,
    /// Pages are there only while the profile is open.
    ProfileNotRunning,
    /// It has been shown out.
    AgentNotFound,
    /// It was opened in the usual mode, without a channel for agents.
    ProfileNotManaged,
    ProfileWithPerson,
    ProfileWithOtherAgent,
    TabNotFound,
    /// A page does not do what is wanted; `reason` tells why.
    PageProblem,
    Internal,
}

impl ErrorCode {
    /// The wire name, identical to the serde form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ValidationError => "VALIDATION_ERROR",
            Self::Busy => "BUSY",
            Self::QueueFull => "QUEUE_FULL",
            Self::Cancelled => "CANCELLED",
            Self::Timeout => "TIMEOUT",
            Self::StorageError => "STORAGE_ERROR",
            Self::DiskFull => "DISK_FULL",
            Self::ConfirmationRequired => "CONFIRMATION_REQUIRED",
            Self::NotAllowed => "NOT_ALLOWED",
            Self::AppNotRunning => "APP_NOT_RUNNING",
            Self::ProfileNotFound => "PROFILE_NOT_FOUND",
            Self::ProfileInTrash => "PROFILE_IN_TRASH",
            Self::ProfileLocked => "PROFILE_LOCKED",
            Self::GroupNotFound => "GROUP_NOT_FOUND",
            Self::StageNotFound => "STAGE_NOT_FOUND",
            Self::ProfileRunning => "PROFILE_RUNNING",
            Self::EngineNotInstalled => "ENGINE_NOT_INSTALLED",
            Self::EngineInUse => "ENGINE_IN_USE",
            Self::RouteNotFound => "ROUTE_NOT_FOUND",
            Self::RouteInUse => "ROUTE_IN_USE",
            Self::ExtensionNotFound => "EXTENSION_NOT_FOUND",
            Self::VaultLocked => "VAULT_LOCKED",
            Self::ProfileNotRunning => "PROFILE_NOT_RUNNING",
            Self::AgentNotFound => "AGENT_NOT_FOUND",
            Self::ProfileNotManaged => "PROFILE_NOT_MANAGED",
            Self::ProfileWithPerson => "PROFILE_WITH_PERSON",
            Self::ProfileWithOtherAgent => "PROFILE_WITH_OTHER_AGENT",
            Self::TabNotFound => "TAB_NOT_FOUND",
            Self::PageProblem => "PAGE_PROBLEM",
            Self::Internal => "INTERNAL",
        }
    }

    /// Whether repeating the same call later can succeed.
    #[must_use]
    pub fn is_retryable(self) -> bool {
        matches!(self, Self::Busy | Self::Timeout | Self::QueueFull)
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An i18n key with arguments; the UI renders the text, the core never builds sentences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UserMessage {
    pub key: String,
    pub args: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, thiserror::Error)]
#[error("{code}: {} ({error_id})", message.key)]
pub struct CommandError {
    pub code: ErrorCode,
    pub message: UserMessage,
    pub error_id: ErrorId,
    pub retryable: bool,
}

impl CommandError {
    /// The message key is `errors.<CODE>`; `retryable` follows the code.
    #[must_use]
    pub fn new<'a>(code: ErrorCode, args: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        Self {
            code,
            message: UserMessage {
                key: format!("errors.{}", code.as_str()),
                args: args
                    .into_iter()
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect(),
            },
            error_id: ErrorId::random(),
            retryable: code.is_retryable(),
        }
    }
}

/// Implemented by each crate's error type so the core can pick the user-facing code.
pub trait HasErrorCode {
    fn code(&self) -> ErrorCode;

    /// What a `VALIDATION_ERROR` is about, for a caller that has its own words for it, such
    /// as `name_taken`.
    fn reason(&self) -> Option<&'static str> {
        None
    }
}
