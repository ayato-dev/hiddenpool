//! Commands of fingerprints (06 §7.5, 04 §13).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::profiles::Changed;
use super::{Ack, CommandMeta, Request};
use crate::id::{HistoryId, ProfileId};
use crate::identity::{Choices, Identity, IdentityEdit, ReplacedIdentity, SelfCheck};
use crate::session::LaunchProblem;

/// The fingerprint of a profile: what computer sites see, its history and the last check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintGet {
    pub profile_id: ProfileId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintOutput {
    pub identity: Identity,
    /// The latest first.
    pub history: Vec<ReplacedIdentity>,
    /// What it may be changed to on this computer.
    #[serde(default)]
    pub choices: Choices,
    /// What a page saw last. Another fingerprint begins without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<SelfCheck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checking: Option<Checking>,
}

/// What became of a check that has no result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Checking {
    Running,
    Failed { problem: LaunchProblem },
}

impl Request for FingerprintGet {
    const NAME: &'static str = "fingerprint_get";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = FingerprintOutput;
}

/// Gives closed profiles new fingerprints, so that sites see new computers. The old ones stay in
/// the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintRegenerate {
    pub profile_ids: Vec<ProfileId>,
}

impl Request for FingerprintRegenerate {
    const NAME: &'static str = "fingerprint_regenerate";
    const META: CommandMeta = CommandMeta::immediate(false);
    type Output = Changed;
}

/// Changes the fingerprint of a closed profile by hand. The one before goes to the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintUpdate {
    pub profile_id: ProfileId,
    #[serde(flatten)]
    pub edit: IdentityEdit,
}

impl Request for FingerprintUpdate {
    const NAME: &'static str = "fingerprint_update";
    const META: CommandMeta = CommandMeta::immediate(false);
    type Output = FingerprintOutput;
}

/// Opens a hidden browser with the fingerprint and the proxy of a profile and compares what a site
/// sees. Answers at once; `fingerprint_get` tells the result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintCheck {
    pub profile_id: ProfileId,
}

impl Request for FingerprintCheck {
    const NAME: &'static str = "fingerprint_check";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = Ack;
}

/// Brings a fingerprint back from the history. The present one takes its place there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintRestore {
    pub profile_id: ProfileId,
    pub history_id: HistoryId,
}

impl Request for FingerprintRestore {
    const NAME: &'static str = "fingerprint_restore";
    const META: CommandMeta = CommandMeta::immediate(false);
    type Output = FingerprintOutput;
}
