//! Errors of the core and their mapping to the user-facing `CommandError`.

use std::fmt::Display;

use hp_domain::error::{CommandError, ErrorCode, HasErrorCode};
use hp_domain::extension::PackageProblem;
use hp_domain::identity::{AgentProblem, EditProblem, ReadProblem};
use hp_domain::query::QueryError;
use hp_domain::route::ProxyProblem;
use hp_domain::route::tor::TorProblem;
use hp_domain::route::tunnel::TunnelProblem;
use hp_domain::route::xray::ServerProblem;
use hp_domain::settings::SettingsError;
use hp_domain::subscription::FetchProblem;
use hp_engines::PackagesError;
use hp_platform::PlatformError;
use hp_store::StoreError;

use crate::pages::PagesError;
use crate::transfer::TransferProblem;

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
    #[error(transparent)]
    Subscription(#[from] FetchProblem),
    #[error(transparent)]
    Extension(#[from] PackageProblem),
    #[error(transparent)]
    Fingerprint(#[from] EditProblem),
    #[error(transparent)]
    Reading(#[from] ReadProblem),
    #[error(transparent)]
    Tor(#[from] TorProblem),
    #[error(transparent)]
    Tunnel(#[from] TunnelProblem),
    #[error(transparent)]
    Server(#[from] ServerProblem),
    #[error(transparent)]
    Tools(#[from] hp_engines::IndexError),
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
    #[error("{0}")]
    Query(#[from] QueryError),
    #[error(transparent)]
    Packages(#[from] PackagesError),
    #[error(transparent)]
    Transfer(#[from] TransferProblem),
    #[error(transparent)]
    Pages(#[from] PagesError),
    #[error("the system gives no random numbers")]
    NoRandomness,
    #[error("the browser of a profile is open")]
    ProfileRunning,
    #[error("profiles are pinned to this version of the browser")]
    EnginePinned,
    #[error(transparent)]
    Proxy(#[from] ProxyProblem),
    #[error("the program itself goes online through this proxy")]
    ProgramGoesThrough,
    /// A value of a request is outside its limits; `reason` is for the caller's own words.
    #[error("{field}: {reason}")]
    Invalid {
        field: &'static str,
        reason: &'static str,
    },
}

impl HasErrorCode for CoreError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::Store(e) => e.code(),
            Self::Settings(e) => e.code(),
            Self::Pages(e) => e.code(),
            Self::Query(_)
            | Self::Proxy(_)
            | Self::Invalid { .. }
            | Self::Subscription(_)
            | Self::Extension(_)
            | Self::Tor(_)
            | Self::Tunnel(_)
            | Self::Server(_)
            | Self::Fingerprint(_)
            | Self::Reading(_)
            | Self::Transfer(_)
            | Self::Packages(PackagesError::Unknown { .. }) => ErrorCode::ValidationError,
            Self::SettingsFile { source, .. }
                if source.kind() == std::io::ErrorKind::StorageFull =>
            {
                ErrorCode::DiskFull
            }
            Self::SettingsFile { .. } => ErrorCode::StorageError,
            Self::ProfileRunning => ErrorCode::ProfileRunning,
            Self::ProgramGoesThrough => ErrorCode::RouteInUse,
            Self::EnginePinned | Self::Packages(PackagesError::InUse { .. }) => {
                ErrorCode::EngineInUse
            }
            Self::Packages(PackagesError::NotInstalled { .. } | PackagesError::Damaged { .. }) => {
                ErrorCode::EngineNotInstalled
            }
            Self::Packages(PackagesError::Busy { .. }) => ErrorCode::Busy,
            _ => ErrorCode::Internal,
        }
    }

    fn reason(&self) -> Option<&'static str> {
        match self {
            Self::Store(e) => e.reason(),
            Self::Invalid { reason, .. } => Some(reason),
            Self::ProgramGoesThrough => Some("program_goes_through"),
            Self::Tunnel(TunnelProblem::Key) | Self::Server(ServerProblem::Key) => Some("vpn_key"),
            Self::Tunnel(_) | Self::Server(_) => Some("vpn_settings"),
            Self::Fingerprint(problem) => Some(match problem {
                EditProblem::Screen => "fingerprint_screen",
                EditProblem::Cores => "fingerprint_cores",
                EditProblem::Memory => "fingerprint_memory",
                EditProblem::Language => "fingerprint_language",
                EditProblem::TimeZone => "fingerprint_time_zone",
                EditProblem::Geolocation => "fingerprint_geolocation",
                EditProblem::WebRtc => "fingerprint_webrtc",
                EditProblem::Device => "fingerprint_device",
                EditProblem::Model | EditProblem::System => "fingerprint_model",
                EditProblem::Gpu | EditProblem::Density | EditProblem::Inputs => {
                    "fingerprint_own_device"
                }
                EditProblem::Agent(AgentProblem::Nonsense) => "fingerprint_agent",
                EditProblem::Agent(AgentProblem::Iphone) => "fingerprint_iphone",
                EditProblem::Agent(AgentProblem::OtherBrowser) => "fingerprint_agent_browser",
                EditProblem::AgentDevice => "fingerprint_agent_device",
                EditProblem::Noise => "fingerprint_noise",
                EditProblem::Browser => "fingerprint_browser",
            }),
            Self::Reading(problem) => Some(match problem {
                ReadProblem::Nothing => "fingerprint_nothing",
                ReadProblem::Iphone => "fingerprint_iphone",
            }),
            Self::Transfer(problem) => Some(match problem {
                TransferProblem::NotOne => "transfer_not_one",
                TransferProblem::Newer => "transfer_newer",
                TransferProblem::Locked => "transfer_locked",
                TransferProblem::WrongPassword => "transfer_wrong_password",
                TransferProblem::Damaged => "transfer_damaged",
                TransferProblem::Unreadable => "transfer_unreadable",
                TransferProblem::NoAccess => "transfer_no_access",
                TransferProblem::NoRoom => "transfer_no_room",
                TransferProblem::Busy => "transfer_busy",
                TransferProblem::Name => "transfer_name",
                TransferProblem::Disk => "transfer_disk",
                TransferProblem::Nothing => "transfer_nothing",
                TransferProblem::Stopped => "transfer_stopped",
            }),
            Self::Tor(problem) => Some(match problem {
                TorProblem::Country => "tor_country",
                TorProblem::Bridge => "tor_bridge",
                TorProblem::NoBridges => "tor_no_bridges",
            }),
            Self::Subscription(problem) => Some(match problem {
                FetchProblem::Address => "subscription_address",
                FetchProblem::AddressLost => "subscription_address_lost",
                FetchProblem::Network => "subscription_network",
                FetchProblem::Proxy => "subscription_proxy",
                FetchProblem::Refused { .. } => "subscription_refused",
                FetchProblem::TooLarge => "subscription_too_large",
                FetchProblem::Nothing => "subscription_nothing",
            }),
            Self::Extension(problem) => Some(match problem {
                PackageProblem::Unclear => "extension_unclear",
                PackageProblem::NotFound => "extension_not_found",
                PackageProblem::Network => "extension_network",
                PackageProblem::Proxy => "extension_proxy",
                PackageProblem::Unreadable => "extension_unreadable",
                PackageProblem::NotAnExtension => "extension_not_an_extension",
                PackageProblem::OldFormat => "extension_old_format",
                PackageProblem::Signature => "extension_signature",
                PackageProblem::AnotherOne => "extension_another_one",
                PackageProblem::TooLarge => "extension_too_large",
                PackageProblem::Unsafe => "extension_unsafe",
                PackageProblem::Broken => "extension_broken",
                PackageProblem::OldManifest => "extension_old_manifest",
                PackageProblem::ChangesProxy => "extension_changes_proxy",
                PackageProblem::Disk => "extension_disk",
            }),
            Self::Packages(PackagesError::Unknown { .. }) => Some("engine_unknown"),
            Self::Proxy(problem) => Some(match problem {
                ProxyProblem::Login => "proxy_login",
                ProxyProblem::LoginNotUsed => "proxy_login_not_used",
                ProxyProblem::Password => "proxy_password",
                ProxyProblem::PasswordNotUsed => "proxy_password_not_used",
                ProxyProblem::PasswordMissing => "proxy_password_missing",
                ProxyProblem::Key(_) => "proxy_key",
            }),
            _ => None,
        }
    }
}

/// The answer to a command for a page. The cause goes to the caller only: it may name what is
/// on the page, and the log keeps nothing of that.
pub(crate) fn page_error(error: &PagesError) -> CommandError {
    let code = error.code();
    let detail = error.to_string();
    let told = CommandError::new(code, [("detail", detail.as_str())]);
    tracing::info!(error_id = %told.error_id, %code, "a page did not do what was wanted");
    told
}

/// Turns an internal failure into the error the caller sees. The cause goes to the log next to
/// the error id; only validation problems carry their text to the caller.
pub(crate) fn command_error<E: HasErrorCode + Display>(error: &E) -> CommandError {
    let code = error.code();
    let detail = error.to_string();
    let mut args = Vec::new();
    if code == ErrorCode::ValidationError {
        args.extend([("field", "params"), ("detail", detail.as_str())]);
    }
    args.extend(error.reason().map(|reason| ("reason", reason)));
    let command_error = CommandError::new(code, args);
    tracing::error!(
        error_id = %command_error.error_id,
        code = %code,
        cause = %detail,
        "command failed"
    );
    command_error
}
