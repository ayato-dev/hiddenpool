//! Commands of fingerprints (06 §7.5, 04 §13).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::profiles::Changed;
use super::{Ack, CommandMeta, Request};
use crate::id::{HistoryId, PresetId, ProfileId};
use crate::identity::{
    Choices, DeviceKind, DeviceParts, EditField, Identity, IdentityEdit, Model, Preset,
    ReplacedIdentity, SelfCheck,
};
use crate::profile::{EngineId, PresetName};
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
/// phones, everything in which fits together. Pass the `device` and a `code` as `model` to
/// `profile_create`.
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

/// Puts a device together out of its parts and changes nothing. Takes one step at a time: begin with
/// the `device`, and then change what `choices` offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceBuild {
    /// `aliasmode` or `camoucat`.
    pub engine: EngineId,
    /// The `parts` of the last answer.
    #[serde(default)]
    pub so_far: DeviceParts,
    /// The next step. Whatever does not go with it any more gives way to the nearest that does.
    #[serde(flatten)]
    pub change: DeviceParts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceBuildOutput {
    /// The whole device: for the next step, for `profile_create` and for `preset_create`.
    pub parts: DeviceParts,
    /// The same as a fingerprint. Every profile gets a seed of its own instead of this one.
    pub identity: Identity,
    /// What each part may be changed to.
    pub choices: Choices,
}

request!(
    DeviceBuild,
    "device_build",
    CommandMeta::immediate(true),
    DeviceBuildOutput
);

/// The devices the person has put aside. Pass an `id` as `preset_id` to `profile_create` or to
/// `preset_apply`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PresetList {}

request!(
    PresetList,
    "preset_list",
    CommandMeta::immediate(true),
    Vec<Preset>
);

/// Puts a device aside under a name: that of a profile, or one described here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PresetCreate {
    pub name: PresetName,
    /// The profile whose device it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    /// Without a profile: the browser the device is for, `aliasmode` or `camoucat`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineId>,
    /// Without a profile: the device, as `device_build` answers. With one: what is different.
    #[serde(flatten)]
    pub parts: DeviceParts,
}

request!(
    PresetCreate,
    "preset_create",
    CommandMeta::immediate(false),
    Preset
);

/// Gives a preset another name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PresetRename {
    pub preset_id: PresetId,
    pub name: PresetName,
}

request!(
    PresetRename,
    "preset_rename",
    CommandMeta::immediate(false),
    Preset
);

/// Removes a preset. The profiles that have its device keep it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PresetDelete {
    pub preset_id: PresetId,
}

request!(
    PresetDelete,
    "preset_delete",
    CommandMeta {
        dangerous: true,
        ..CommandMeta::immediate(false)
    },
    Ack
);

/// Gives closed profiles the device of a preset, as far as this computer can show it. They have to
/// have the browser of the preset. The fingerprints before go to the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PresetApply {
    pub preset_id: PresetId,
    pub profile_ids: Vec<ProfileId>,
}

request!(
    PresetApply,
    "preset_apply",
    CommandMeta::immediate(false),
    Changed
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
