//! User-facing error codes and the error returned by every command.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{ErrorId, ProfileId};

macro_rules! error_codes {
    ($($(#[$note:meta])* $code:ident => $name:literal,)+) => {
        /// Stable error codes (01 §11.2). Later milestones extend the catalog.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
        pub enum ErrorCode {
            $($(#[$note])* #[serde(rename = $name)] $code),+
        }

        impl ErrorCode {
            pub const ALL: &'static [Self] = &[$(Self::$code),+];

            /// The wire name, identical to the serde form.
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$code => $name),+
                }
            }
        }
    };
}

error_codes! {
    ValidationError => "VALIDATION_ERROR",
    Busy => "BUSY",
    Cancelled => "CANCELLED",
    Timeout => "TIMEOUT",
    StorageError => "STORAGE_ERROR",
    DiskFull => "DISK_FULL",
    ConfirmationRequired => "CONFIRMATION_REQUIRED",
    /// An agent wants more than the person lets it.
    NotAllowed => "NOT_ALLOWED",
    AppNotRunning => "APP_NOT_RUNNING",
    ProfileNotFound => "PROFILE_NOT_FOUND",
    ProfileInTrash => "PROFILE_IN_TRASH",
    ProfileLocked => "PROFILE_LOCKED",
    GroupNotFound => "GROUP_NOT_FOUND",
    StageNotFound => "STAGE_NOT_FOUND",
    /// This can be done only while the profile is closed.
    ProfileRunning => "PROFILE_RUNNING",
    EngineNotInstalled => "ENGINE_NOT_INSTALLED",
    /// A version of a browser that profiles or a running program need.
    EngineInUse => "ENGINE_IN_USE",
    RouteNotFound => "ROUTE_NOT_FOUND",
    /// Profiles or chains go through it.
    RouteInUse => "ROUTE_IN_USE",
    ExtensionNotFound => "EXTENSION_NOT_FOUND",
    /// The passwords of proxies cannot be read or written.
    VaultLocked => "VAULT_LOCKED",
    /// Pages are there only while the profile is open.
    ProfileNotRunning => "PROFILE_NOT_RUNNING",
    /// It has been shown out.
    AgentNotFound => "AGENT_NOT_FOUND",
    /// It was opened in the usual mode, without a channel for agents.
    ProfileNotManaged => "PROFILE_NOT_MANAGED",
    ProfileWithPerson => "PROFILE_WITH_PERSON",
    ProfileWithOtherAgent => "PROFILE_WITH_OTHER_AGENT",
    TabNotFound => "TAB_NOT_FOUND",
    /// A page does not do what is wanted; `reason` tells why.
    PageProblem => "PAGE_PROBLEM",
    Internal => "INTERNAL",
}

impl ErrorCode {
    /// Whether repeating the same call later can succeed.
    #[must_use]
    pub fn is_retryable(self) -> bool {
        matches!(self, Self::Busy | Self::Timeout)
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

    /// Nobody has it, or it is not for whoever has asked.
    #[must_use]
    pub fn unknown_command(name: &str) -> Self {
        let args = [("field", "command"), ("value", name)];
        Self::new(ErrorCode::ValidationError, args)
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

    /// The profile that is in the way. Whoever has asked for something with many learns from it
    /// which one that is.
    fn profile(&self) -> Option<ProfileId> {
        None
    }
}
