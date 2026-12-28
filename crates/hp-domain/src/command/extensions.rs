//! Commands of extensions (05 §13).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::profiles::ProfilesOutput;
use super::{Ack, CommandMeta, Request};
use crate::catalogue::ReadyExtension;
use crate::error::CommandError;
use crate::extension::{ExtensionCard, ExtensionSet, Family};
use crate::id::{ExtensionId, ExtensionSetId, ProfileId};
use crate::profile::GroupName;

const READ: CommandMeta = CommandMeta::immediate(true);
const WRITE: CommandMeta = CommandMeta::immediate(false);
const DANGER: CommandMeta = CommandMeta {
    dangerous: true,
    ..WRITE
};

/// Lists the extensions of the library, the sets they are in and which profiles have them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionList {}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionListOutput {
    pub extensions: Vec<ExtensionCard>,
    pub sets: Vec<ExtensionSet>,
    /// Newer versions are being looked for.
    pub is_checking: bool,
}

request!(ExtensionList, "extension_list", READ, ExtensionListOutput);

/// Puts an extension into the library, or a newer version in the place of the one that is
/// there; one that wants more rights waits for the person. A file or a folder does not take the
/// place of an extension: delete that one first. No profile gets it by that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionAdd {
    /// The address of its page in a store, its identifier, or a file or a folder.
    pub source: String,
}

request!(ExtensionAdd, "extension_add", WRITE.slow(), ExtensionCard);

/// Lists the ready extensions the program offers by itself, open source and each from its author,
/// and tells which of them the library has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionCatalogue {}

request!(
    ExtensionCatalogue,
    "extension_catalogue",
    READ,
    Vec<ReadyExtension>
);

/// Puts a ready extension into the library, for every browser it is made for. What is there
/// already stays. No profile gets it by that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionCatalogueAdd {
    /// Its `id` in `extension_catalogue`.
    pub entry: String,
    /// Only for the browsers of these families. Empty: for all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub families: Vec<Family>,
}

/// What of it is in the library now. When nothing is, the command is refused as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionCatalogueAdded {
    pub added: Vec<ExtensionCard>,
    pub refused: Vec<RefusedBuild>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RefusedBuild {
    pub family: Family,
    pub error: CommandError,
}

request!(
    ExtensionCatalogueAdd,
    "extension_catalogue_add",
    WRITE.slow(),
    ExtensionCatalogueAdded
);

/// Removes extensions from the library. Profiles lose them at their next start, together with their
/// data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionDelete {
    pub extension_ids: Vec<ExtensionId>,
}

request!(ExtensionDelete, "extension_delete", DANGER, Ack);

/// Looks for newer versions in the stores and puts them into the library.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionCheckUpdates {}

/// What has come of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionUpdates {
    pub updated: usize,
    /// Extensions whose newer version wants more than the person has agreed to.
    pub waiting: usize,
}

request!(
    ExtensionCheckUpdates,
    "extension_check_updates",
    WRITE.slow(),
    ExtensionUpdates
);

/// Agrees with the new rights a newer version of an extension wants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionAcceptUpdate {
    pub extension_id: ExtensionId,
    /// The one that is agreed to, from `waiting`. Without it: whichever waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

request!(
    ExtensionAcceptUpdate,
    "extension_accept_update",
    WRITE,
    ExtensionCard
);

/// Adds a named set of extensions that can be given to profiles together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionSetCreate {
    pub name: GroupName,
    #[serde(default)]
    pub extension_ids: Vec<ExtensionId>,
}

request!(
    ExtensionSetCreate,
    "extension_set_create",
    WRITE,
    ExtensionSet
);

/// Changes a set of extensions; a missing field stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionSetUpdate {
    pub set_id: ExtensionSetId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<GroupName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension_ids: Option<Vec<ExtensionId>>,
}

request!(
    ExtensionSetUpdate,
    "extension_set_update",
    WRITE,
    ExtensionSet
);

/// Removes a set. Its extensions stay in the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionSetDelete {
    pub set_id: ExtensionSetId,
}

request!(ExtensionSetDelete, "extension_set_delete", DANGER, Ack);

/// Gives sets and extensions to profiles, or takes them away. What is not named stays. An open
/// profile gets them at its next start.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ProfileExtensions {
    pub profile_ids: Vec<ProfileId>,
    pub add_sets: Vec<ExtensionSetId>,
    pub remove_sets: Vec<ExtensionSetId>,
    pub add: Vec<ExtensionId>,
    pub remove: Vec<ExtensionId>,
}

// Answers with the profiles as they were before.
request!(
    ProfileExtensions,
    "profile_extensions",
    WRITE,
    ProfilesOutput
);
