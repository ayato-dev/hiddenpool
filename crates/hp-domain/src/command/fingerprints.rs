//! Commands of fingerprints (06 §7.5, 04 §13).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::profiles::Changed;
use super::{Ack, CommandMeta, Request};
use crate::id::{HistoryId, ProfileId};
use crate::identity::{
    Choices, DeviceKind, EditField, Identity, IdentityEdit, Model, ReplacedIdentity, SelfCheck,
};
use crate::profile::EngineId;
use crate::session::LaunchProblem;

/// The fingerprint of a profile: what computer sites see, its history and the last check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintGet {
    pub profile_id: ProfileId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintOutput {
    pub identity: Identity,
    /// How the browser introduces itself to sites.
    #[serde(default)]
    pub user_agent: String,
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

request!(
    FingerprintGet,
    "fingerprint_get",
    CommandMeta::immediate(true),
    FingerprintOutput
);

/// The ready devices a new profile can pass for on this computer: whole laptops, desktops, Macs and
/// phones, everything in which fits together. Pass a `code` as `model` to `profile_create`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceModels {
    /// `aliasmode` or `camoucat`.
    pub engine: EngineId,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceModelsOutput {
    pub devices: Vec<ModelsOfDevice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModelsOfDevice {
    pub device: DeviceKind,
    pub models: Vec<Model>,
}

request!(
    DeviceModels,
    "device_models",
    CommandMeta::immediate(true),
    DeviceModelsOutput
);

/// Gives closed profiles new fingerprints, so that sites see new computers. The old ones stay in
/// the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintRegenerate {
    pub profile_ids: Vec<ProfileId>,
}

request!(
    FingerprintRegenerate,
    "fingerprint_regenerate",
    CommandMeta::immediate(false),
    Changed
);

/// Changes the fingerprint of a closed profile by hand. The one before goes to the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintUpdate {
    pub profile_id: ProfileId,
    #[serde(flatten)]
    pub edit: IdentityEdit,
}

request!(
    FingerprintUpdate,
    "fingerprint_update",
    CommandMeta::immediate(false),
    FingerprintOutput
);

/// Opens a hidden browser with the fingerprint and the proxy of a profile and compares what a site
/// sees. Answers at once; `fingerprint_get` tells the result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintCheck {
    pub profile_id: ProfileId,
}

request!(
    FingerprintCheck,
    "fingerprint_check",
    CommandMeta::immediate(true),
    Ack
);

/// Brings a fingerprint back from the history. The present one takes its place there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintRestore {
    pub profile_id: ProfileId,
    pub history_id: HistoryId,
}

request!(
    FingerprintRestore,
    "fingerprint_restore",
    CommandMeta::immediate(false),
    FingerprintOutput
);

/// Reads a fingerprint out of a text and changes nothing: what `fingerprint_get` gives, the JSON of
/// another program, or a User-Agent. Pass the `edit` to `fingerprint_update` to apply it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintRead {
    pub profile_id: ProfileId,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FingerprintReadOutput {
    pub edit: IdentityEdit,
    /// What the text says but this browser or this computer cannot show.
    pub left_out: Vec<EditField>,
}

request!(
    FingerprintRead,
    "fingerprint_read",
    CommandMeta::immediate(true),
    FingerprintReadOutput
);
