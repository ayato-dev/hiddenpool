//! Service commands: status, snapshot, operations and quitting (01 §4.2).

use serde::{Deserialize, Serialize};

use super::{Ack, CommandKind, CommandMeta, LimiterClass, OperationOutcome, Request, TargetKind};
use crate::event::OperationProgress;
use crate::id::OperationId;
use crate::settings::Limits;

const fn meta(read_only: bool, kind: CommandKind) -> CommandMeta {
    CommandMeta {
        read_only,
        dangerous: false,
        kind,
        target: TargetKind::None,
        limiter: LimiterClass::None,
        ui_only: false,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemStatus {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemStatusOutput {
    pub version: String,
    pub limits: Limits,
    /// Child processes the core supervises; zero until profiles and workers exist.
    pub process_count: u32,
}

impl Request for SystemStatus {
    const NAME: &'static str = "system_status";
    const META: CommandMeta = meta(true, CommandKind::Immediate);
    type Output = SystemStatusOutput;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemSnapshot {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperationState {
    Running,
    Finished,
}

/// Current state of one operation, as returned by `operation_get` and in snapshots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemSnapshotOutput {
    pub operations: Vec<OperationInfo>,
    pub settings_revision: u64,
}

impl Request for SystemSnapshot {
    const NAME: &'static str = "system_snapshot";
    const META: CommandMeta = meta(true, CommandKind::Immediate);
    type Output = SystemSnapshotOutput;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationGet {
    pub op_id: OperationId,
}

impl Request for OperationGet {
    const NAME: &'static str = "operation_get";
    const META: CommandMeta = meta(true, CommandKind::Immediate);
    type Output = OperationInfo;
}

/// Cancelling twice, or a finished operation, succeeds without effect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationCancel {
    pub op_id: OperationId,
}

impl Request for OperationCancel {
    const NAME: &'static str = "operation_cancel";
    const META: CommandMeta = meta(false, CommandKind::Immediate);
    type Output = Ack;
}

/// Quits the application by the rules of 01 §9.4.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppQuit {}

impl Request for AppQuit {
    const NAME: &'static str = "app_quit";
    const META: CommandMeta = meta(false, CommandKind::Operation);
    type Output = Ack;
}
