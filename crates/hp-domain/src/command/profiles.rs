//! Commands of profiles, the bin, groups, stages and tags (06 §7.2, 07 §3).

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use super::{CommandMeta, Request};
use crate::extension::Chosen;
use crate::id::{GroupId, ProfileId, RouteId, StageId};
use crate::profile::{
    EngineId, Group, GroupName, LabelColor, LaunchMode, LaunchOptions, Note, ProfileCard,
    ProfileKind, ProfileName, Stage, StageName, Tag,
};

/// Profiles one `profile_create` may add.
pub const MAX_CREATED: u32 = 500;

const READ: CommandMeta = CommandMeta::immediate(true);
const WRITE: CommandMeta = CommandMeta::immediate(false);
/// Asks for `--yes` in the CLI and for a person's consent from MCP.
const DANGER: CommandMeta = CommandMeta {
    dangerous: true,
    ..WRITE
};

macro_rules! request {
    ($ty:ty, $name:literal, $meta:expr, $output:ty) => {
        impl Request for $ty {
            const NAME: &'static str = $name;
            const META: CommandMeta = $meta;
            type Output = $output;
        }
    };
}

/// Keeps `null` ("take it away") apart from a missing field ("leave it as it is").
#[allow(
    clippy::option_option,
    reason = "the two levels are the two meanings above"
)]
fn given<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::deserialize(deserializer).map(Some)
}

/// The profiles outside the bin, or those in it, in no particular order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ProfileList {
    /// The search of the profiles screen (07 §3.3).
    pub query: Option<String>,
    pub in_trash: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileListOutput {
    pub items: Vec<ProfileCard>,
    /// Matches `CoreEvent::ProfilesChanged`.
    pub revision: u64,
}

request!(ProfileList, "profile_list", READ, ProfileListOutput);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileGet {
    pub profile_id: ProfileId,
}

request!(ProfileGet, "profile_get", READ, ProfileCard);

/// Creates `count` profiles that differ in the number after the name and in the fingerprint.
/// All of them are created or none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileCreate {
    pub name: ProfileName,
    #[serde(default = "one")]
    pub count: u32,
    pub engine: EngineId,
    /// Without it: the recommended version.
    #[serde(default)]
    pub engine_version: Option<String>,
    #[serde(default)]
    pub group_id: Option<GroupId>,
    /// Missing: the first stage of the list; `null`: no stage.
    #[allow(clippy::option_option, reason = "see `given`")]
    #[serde(
        default,
        deserialize_with = "given",
        skip_serializing_if = "Option::is_none"
    )]
    pub stage_id: Option<Option<StageId>>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub tags: Vec<Tag>,
    #[serde(default)]
    pub note: Note,
    #[serde(default)]
    pub kind: ProfileKind,
    #[serde(default)]
    pub launch_mode: LaunchMode,
    #[serde(default)]
    pub launch: LaunchOptions,
    /// One for each profile in turn, from the beginning again when there are fewer. Without
    /// any the profiles go straight to sites.
    #[serde(default)]
    pub route_ids: Vec<RouteId>,
    #[serde(default)]
    pub extensions: Chosen,
}

fn one() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfilesOutput {
    pub profiles: Vec<ProfileCard>,
}

request!(ProfileCreate, "profile_create", WRITE, ProfilesOutput);

/// What to change; a missing field stays as it is.
#[allow(clippy::option_option, reason = "see `given`")]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ProfilePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<ProfileName>,
    #[serde(deserialize_with = "given", skip_serializing_if = "Option::is_none")]
    pub group_id: Option<Option<GroupId>>,
    #[serde(deserialize_with = "given", skip_serializing_if = "Option::is_none")]
    pub stage_id: Option<Option<StageId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    /// All tags of the profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<Tag>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<Note>,
    /// Only from disposable to persistent (04 §10.5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<ProfileKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_mode: Option<LaunchMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch: Option<LaunchOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_direct_prompt: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_id: Option<RouteId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileUpdate {
    pub profile_id: ProfileId,
    pub patch: ProfilePatch,
}

request!(ProfileUpdate, "profile_update", WRITE, ProfileCard);

/// The same change to many profiles, in one transaction.
#[allow(clippy::option_option, reason = "see `given`")]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ProfileBulkUpdate {
    pub profile_ids: Vec<ProfileId>,
    #[serde(deserialize_with = "given", skip_serializing_if = "Option::is_none")]
    pub set_group_id: Option<Option<GroupId>>,
    #[serde(deserialize_with = "given", skip_serializing_if = "Option::is_none")]
    pub set_stage_id: Option<Option<StageId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_pinned: Option<bool>,
    pub add_tags: Vec<Tag>,
    pub remove_tags: Vec<Tag>,
}

// Answers with the profiles as they were before, so that `ProfileRevert` can undo the change.
request!(
    ProfileBulkUpdate,
    "profile_bulk_update",
    WRITE,
    ProfilesOutput
);

/// Puts the group, the stage, the pin, the tags and the proxy of these profiles back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileRevert {
    pub profiles: Vec<ProfileCard>,
}

request!(
    ProfileRevert,
    "profile_revert",
    CommandMeta {
        ui_only: true,
        ..WRITE
    },
    super::Ack
);

/// A copy with its own fingerprint. The data of the browser stays with the source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileClone {
    pub profile_id: ProfileId,
    pub name: ProfileName,
    /// Missing: the engine of the source.
    #[serde(default)]
    pub engine: Option<EngineId>,
    /// Missing: the kind of the source.
    #[serde(default)]
    pub kind: Option<ProfileKind>,
}

request!(ProfileClone, "profile_clone", WRITE, ProfileCard);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileTrash {
    pub profile_ids: Vec<ProfileId>,
}

/// How many profiles a command has changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Changed {
    pub count: usize,
}

request!(ProfileTrash, "profile_trash", DANGER, Changed);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileRestore {
    pub profile_ids: Vec<ProfileId>,
}

request!(ProfileRestore, "profile_restore", WRITE, Changed);

/// The space the data of these profiles takes, for the question before they go for good.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileDataSize {
    pub profile_ids: Vec<ProfileId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DataSize {
    pub bytes: u64,
}

request!(ProfileDataSize, "profile_data_size", READ, DataSize);

/// Removes profiles from the bin together with the data of their browsers. No way back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfilePurge {
    pub profile_ids: Vec<ProfileId>,
}

/// `kept` profiles stay in the bin: their files are in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Purged {
    pub count: usize,
    pub kept: usize,
}

request!(ProfilePurge, "profile_purge", DANGER, Purged);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrashEmpty {}

request!(TrashEmpty, "trash_empty", DANGER, Purged);

/// In the order the person gave them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GroupList {}

request!(GroupList, "group_list", READ, Vec<Group>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GroupCreate {
    pub name: GroupName,
    #[serde(default)]
    pub color: LabelColor,
}

request!(GroupCreate, "group_create", WRITE, Group);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GroupUpdate {
    pub group_id: GroupId,
    #[serde(default)]
    pub name: Option<GroupName>,
    #[serde(default)]
    pub color: Option<LabelColor>,
    /// The place in the list, from 0.
    #[serde(default)]
    pub order: Option<usize>,
}

request!(GroupUpdate, "group_update", WRITE, Group);

/// The profiles of the group stay, without a group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GroupDelete {
    pub group_id: GroupId,
}

request!(GroupDelete, "group_delete", DANGER, Changed);

/// In the order the person gave them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StageList {}

request!(StageList, "stage_list", READ, Vec<Stage>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StageCreate {
    pub name: StageName,
    #[serde(default)]
    pub color: LabelColor,
}

request!(StageCreate, "stage_create", WRITE, Stage);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StageUpdate {
    pub stage_id: StageId,
    #[serde(default)]
    pub name: Option<StageName>,
    #[serde(default)]
    pub color: Option<LabelColor>,
    /// The place in the list, from 0.
    #[serde(default)]
    pub order: Option<usize>,
}

request!(StageUpdate, "stage_update", WRITE, Stage);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StageDelete {
    pub stage_id: StageId,
    /// Where its profiles go; without it they have no stage.
    #[serde(default)]
    pub move_to_stage_id: Option<StageId>,
}

request!(StageDelete, "stage_delete", DANGER, Changed);

/// In the order of the alphabet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TagList {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TagUse {
    pub tag: Tag,
    pub count: u32,
}

request!(TagList, "tag_list", READ, Vec<TagUse>);

/// Renames a tag in every profile; a name that is taken merges the two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TagRename {
    pub from: Tag,
    pub to: Tag,
}

request!(TagRename, "tag_rename", WRITE, Changed);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TagDelete {
    pub tag: Tag,
}

request!(TagDelete, "tag_delete", DANGER, Changed);
