//! Domain types without I/O: ids, time, secrets, errors, settings and the command bus types.

pub mod agent;
pub mod app_id;
pub mod backup;
pub mod catalogue;
pub mod clock;
pub mod command;
pub mod cookie;
pub mod engine;
pub mod error;
pub mod event;
pub mod extension;
pub mod geo;
pub mod host;
pub mod id;
pub mod identity;
pub mod memory;
pub mod page;
pub mod profile;
pub mod query;
pub mod route;
pub mod secret;
pub mod session;
pub mod settings;
pub mod subscription;
pub mod text;
pub mod update;

pub use clock::{Clock, SystemClock};
pub use error::{CommandError, ErrorCode, HasErrorCode, UserMessage};
pub use id::{
    AgentId, AskId, ErrorId, ExtensionId, ExtensionSetId, GroupId, HistoryId, OperationId,
    ParseIdError, PresetId, ProfileId, RequestId, RouteId, StageId, SubscriptionId,
};
pub use secret::Secret;
