//! Service commands: status, snapshot, report, storage and operations (01 §4.2).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Ack, CommandMeta, OperationOutcome, Request};
use crate::event::OperationProgress;
use crate::id::OperationId;
use crate::settings::Limits;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SystemStatus {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SystemStatusOutput {
    pub version: String,
    pub limits: Limits,
    /// Child processes the core supervises; zero until profiles and workers exist.
    pub process_count: u32,
}

impl Request for SystemStatus {
    const NAME: &'static str = "system_status";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = SystemStatusOutput;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SystemSnapshot {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum OperationState {
    Running,
    Finished,
}

/// Current state of one operation, as returned by `operation_get` and in snapshots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OperationInfo {
    pub op_id: OperationId,
    /// Name of the command that started it.
    pub command: String,
    pub started_at_ms: i64,
    pub state: OperationState,
    pub progress: Option<OperationProgress>,
    /// Set once `state` is `Finished`.
    pub outcome: Option<OperationOutcome>,
}

/// Runtime state with revisions (01 §4.7); profiles and routes join it in later milestones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SystemSnapshotOutput {
    pub operations: Vec<OperationInfo>,
    pub settings_revision: u64,
}

impl Request for SystemSnapshot {
    const NAME: &'static str = "system_snapshot";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = SystemSnapshotOutput;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OperationGet {
    pub op_id: OperationId,
}

impl Request for OperationGet {
    const NAME: &'static str = "operation_get";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = OperationInfo;
}

/// Text for a bug report: versions, settings that were corrected, the last crash. No secrets
/// and no user name (01 §11.4).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SystemReport {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SystemReportOutput {
    pub text: String,
}

impl Request for SystemReport {
    const NAME: &'static str = "system_report";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = SystemReportOutput;
}

/// Where the data lives and how much space it takes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StorageUsage {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FolderKind {
    /// Settings, the database and the logs.
    Data,
    Profiles,
    Components,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FolderUsage {
    pub kind: FolderKind,
    pub path: String,
    pub bytes: u64,
}

/// Folders that do not exist yet are left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StorageUsageOutput {
    pub folders: Vec<FolderUsage>,
}

impl Request for StorageUsage {
    const NAME: &'static str = "storage_usage";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = StorageUsageOutput;
}

/// Cancelling twice, or a finished operation, succeeds without effect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OperationCancel {
    pub op_id: OperationId,
}

impl Request for OperationCancel {
    const NAME: &'static str = "operation_cancel";
    const META: CommandMeta = CommandMeta::immediate(false);
    type Output = Ack;
}
