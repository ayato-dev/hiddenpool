//! Commands of fingerprints (06 §7.5, 04 §13).

use serde::{Deserialize, Serialize};

use super::profiles::Changed;
use super::{CommandMeta, Request};
use crate::id::{HistoryId, ProfileId};
use crate::identity::{Choices, Identity, IdentityEdit, ReplacedIdentity};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FingerprintGet {
    pub profile_id: ProfileId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FingerprintOutput {
    pub identity: Identity,
    /// The latest first.
    pub history: Vec<ReplacedIdentity>,
    /// What it may be changed to on this computer.
    #[serde(default)]
    pub choices: Choices,
}

impl Request for FingerprintGet {
    const NAME: &'static str = "fingerprint_get";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = FingerprintOutput;
}

/// Gives the profiles new computers. The old ones stay in the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FingerprintRegenerate {
    pub profile_ids: Vec<ProfileId>,
}

impl Request for FingerprintRegenerate {
    const NAME: &'static str = "fingerprint_regenerate";
    const META: CommandMeta = CommandMeta::immediate(false);
    type Output = Changed;
}

/// Changes the fingerprint by hand. The one before goes to the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// Brings an identity back from the history. The present one takes its place there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FingerprintRestore {
    pub profile_id: ProfileId,
    pub history_id: HistoryId,
}

impl Request for FingerprintRestore {
    const NAME: &'static str = "fingerprint_restore";
    const META: CommandMeta = CommandMeta::immediate(false);
    type Output = FingerprintOutput;
}
