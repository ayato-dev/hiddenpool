//! Events the core publishes on its broadcast channel (01 §4.4, §4.7).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::OperationOutcome;
use crate::error::UserMessage;
use crate::id::OperationId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Level {
    Info,
    Warn,
    Error,
}

/// The step an operation is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum StepKind {
    Shutdown,
    /// Profiles go into a file or come out of one.
    Transfer,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum ProgressDetail {
    None,
    QueuePosition(u32),
    TorBootstrap(u8),
    Bytes { done: u64, total: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OperationProgress {
    pub op_id: OperationId,
    pub step: StepKind,
    pub step_index: u8,
    pub step_count: u8,
    /// 0.0..=1.0 when the step can be measured.
    pub fraction: Option<f32>,
    pub detail: ProgressDetail,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum OperationEvent {
    Started {
        op_id: OperationId,
    },
    Progress(OperationProgress),
    Finished {
        op_id: OperationId,
        outcome: OperationOutcome,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum CoreEvent {
    Operation(OperationEvent),
    Notification {
        level: Level,
        message: UserMessage,
    },
    SettingsChanged {
        revision: u64,
    },
    /// Profiles, groups, stages or tags are not what they were.
    ProfilesChanged {
        revision: u64,
    },
    /// Proxies are not what they were.
    RoutesChanged,
    /// A version of a browser is in another state, or its download went on.
    EnginesChanged,
    /// A profile is opening, has opened or closed.
    SessionsChanged,
    /// An agent has come or gone, waits for an answer or has done something.
    AgentsChanged,
    /// There is a newer version of the program, or its way here went on.
    UpdateChanged,
    /// The library of extensions or a set of them is not what it was.
    ExtensionsChanged,
}
