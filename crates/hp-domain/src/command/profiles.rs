//! Commands of profiles, the bin, groups, stages and tags (06 §7.2, 07 §3).

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use super::{CommandMeta, Request};
use crate::extension::Chosen;
use crate::id::{GroupId, PresetId, ProfileId, RouteId, StageId};
use crate::identity::DeviceParts;
use crate::profile::{
    EngineId, Group, GroupName, LabelColor, LaunchMode, LaunchOptions, Note, Picture, ProfileCard,
    ProfileKind, ProfileName, Stage, StageName, Tag, VersionId,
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

/// Lists the profiles with everything about them but their browsing data. `query` filters:
/// words from the name, `tag:x`, `group:x`, `proxy:x`, `state:running`; several narrow it down.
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

/// Everything about one profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileGet {
    pub profile_id: ProfileId,
}

request!(ProfileGet, "profile_get", READ, ProfileCard);

/// Creates `count` profiles that differ in the number after the name and in the fingerprint. All of
/// them are created or none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileCreate {
    pub name: ProfileName,
    #[serde(default = "one")]
    pub count: u32,
    /// `aliasmode`, with Chromium inside, or `camoucat`, with Firefox.
    pub engine: EngineId,
    /// One of `engine_list`. Without it: the recommended version.
    #[serde(default)]
    pub engine_version: Option<VersionId>,
    /// The device sites see: that of a preset from `preset_list`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<PresetId>,
    /// The `device`: `this` computer, which is what it is without a word, another one with
    /// `windows`, a `mac`, `linux`, or a phone with `android` or an `iphone` (only `aliasmode`).
    /// What is not told of it is drawn.
    #[serde(flatten)]
    pub parts: DeviceParts,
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
    /// Without it the program draws a beast from the id.
    #[serde(default)]
    pub picture: Option<Picture>,
    #[serde(default)]
    pub kind: ProfileKind,
    /// `managed`: agents can work with its pages when a person opens it for themselves. Only the
    /// person can choose it; those you open are open to you anyway.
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
    /// `null`: the beast the program draws from the id.
    #[serde(deserialize_with = "given", skip_serializing_if = "Option::is_none")]
    pub picture: Option<Option<Picture>>,
    /// Only from disposable to persistent, and only while it is closed (04 §10.5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<ProfileKind>,
    /// `managed`: agents can work with its pages when a person opens it for themselves. Only the
    /// person can choose it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_mode: Option<LaunchMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch: Option<LaunchOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_direct_prompt: Option<bool>,
    /// Tell nobody when the proxy shows another address of the same country.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignores_new_address: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_id: Option<RouteId>,
}

/// Changes one profile: its name, picture, group, stage, tags, note, proxy and how it opens. An open profile
/// gets some of it at its next start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileUpdate {
    pub profile_id: ProfileId,
    pub patch: ProfilePatch,
}

request!(ProfileUpdate, "profile_update", WRITE, ProfileCard);

/// Makes the same change to many profiles, all or none. Answers with the profiles as they were
/// before.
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_skip_direct_prompt: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_ignores_new_address: Option<bool>,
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

/// A part of a profile that `ProfileRevert` can put back.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ProfilePart {
    Name,
    Group,
    Stage,
    Pin,
    Tags,
    Note,
    Picture,
    LaunchMode,
    NewAddress,
    Launch,
    Route,
    Extensions,
}

/// Puts these parts of the profiles back. Whatever else has been changed since stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileRevert {
    /// As they were before the change.
    pub profiles: Vec<ProfileCard>,
    /// What the change has touched.
    pub parts: BTreeSet<ProfilePart>,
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

/// Copies a profile. The copy gets its own fingerprint, and the browsing data stays with the
/// source.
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

/// Moves profiles from an older version of their browser to the newest one, which has to be
/// installed or on its way. There is no way back to the older one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileUpdateBrowser {
    /// Empty: all of them, in the bin too.
    #[serde(default)]
    pub profile_ids: Vec<ProfileId>,
}

/// How many profiles of an older browser there were.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BrowsersUpdated {
    pub updated: usize,
    /// They get it by themselves, as soon as they are closed and it is downloaded.
    pub waiting: usize,
    /// Nobody sees what these need until their password is given. They stay as they are.
    pub locked: usize,
}

request!(
    ProfileUpdateBrowser,
    "profile_update_browser",
    DANGER,
    BrowsersUpdated
);

/// Moves closed profiles to the bin. They can be brought back from there.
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

/// Brings profiles back from the bin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileRestore {
    pub profile_ids: Vec<ProfileId>,
}

request!(ProfileRestore, "profile_restore", WRITE, Changed);

/// Tells how much space the browsing data of these profiles takes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileDataSize {
    pub profile_ids: Vec<ProfileId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DataSize {
    pub bytes: u64,
}

// Files are counted for as long as it takes.
request!(ProfileDataSize, "profile_data_size", READ.slow(), DataSize);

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

/// Removes everything in the bin together with the browsing data. No way back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrashEmpty {}

request!(TrashEmpty, "trash_empty", DANGER, Purged);

/// Lists the groups of profiles in the order the person gave them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GroupList {}

request!(GroupList, "group_list", READ, Vec<Group>);

/// Adds a group of profiles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GroupCreate {
    pub name: GroupName,
    #[serde(default)]
    pub color: LabelColor,
}

request!(GroupCreate, "group_create", WRITE, Group);

/// Changes the name, the colour or the place of a group.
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

/// Removes a group. Its profiles stay, without a group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GroupDelete {
    pub group_id: GroupId,
}

request!(GroupDelete, "group_delete", DANGER, Changed);

/// Lists the stages a profile can be at, such as "new" or "warmed up", in their order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StageList {}

request!(StageList, "stage_list", READ, Vec<Stage>);

/// Adds a stage at the end of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StageCreate {
    pub name: StageName,
    #[serde(default)]
    pub color: LabelColor,
}

request!(StageCreate, "stage_create", WRITE, Stage);

/// Changes the name, the colour or the place of a stage.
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

/// Removes a stage. Its profiles go to another one or stay without a stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StageDelete {
    pub stage_id: StageId,
    /// Where its profiles go; without it they have no stage.
    #[serde(default)]
    pub move_to_stage_id: Option<StageId>,
}

request!(StageDelete, "stage_delete", DANGER, Changed);

/// Lists the tags of the profiles and how many profiles have each.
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

/// Takes a tag away from every profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TagDelete {
    pub tag: Tag,
}

request!(TagDelete, "tag_delete", DANGER, Changed);
