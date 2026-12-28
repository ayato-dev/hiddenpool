//! Profiles in one file, to take them to another computer (08 §4). The file may have passwords
//! in it, so only the window makes and reads it.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{CommandKind, CommandMeta, Request};
use crate::id::{GroupId, ProfileId, RouteId};
use crate::profile::{EngineId, ProfileName};
use crate::route::Password;

/// The ending of the file.
pub const EXTENSION: &str = "hiddenpool";

const OPERATION: CommandMeta = CommandMeta {
    ui_only: true,
    kind: CommandKind::Operation,
    ..CommandMeta::immediate(false).slow()
};

/// Making a key of a password takes a second or two.
const LOOK: CommandMeta = CommandMeta {
    ui_only: true,
    ..CommandMeta::immediate(true).slow()
};

/// What goes along with the fingerprint and the settings of a profile, and can stay behind.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum FilePart {
    /// What the browsers have kept: cookies, history, sign-ins.
    BrowserData,
    /// What the browsers have downloaded into the folders of the profiles. Goes only together with
    /// the rest of their data.
    Downloads,
    Proxies,
    /// With what they have kept.
    Extensions,
    /// What tells only their owner something: notes, tags, groups, stages, pins.
    Labels,
}

impl FilePart {
    pub const ALL: [Self; 5] = [
        Self::BrowserData,
        Self::Downloads,
        Self::Proxies,
        Self::Extensions,
        Self::Labels,
    ];
}

/// Writes profiles into a file with everything they need. A profile that has a password goes as
/// it is, sealed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileExport {
    pub profile_ids: Vec<ProfileId>,
    /// A file that is there already is replaced.
    pub path: String,
    /// Without it neither the data of the browsers nor the passwords of the proxies go along:
    /// everybody could read them.
    #[serde(default)]
    pub password: Password,
    #[serde(default)]
    pub without: BTreeSet<FilePart>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileExportOutput {
    pub count: usize,
    pub bytes: u64,
    /// Those that were open: their data could not go along.
    pub without_data: Vec<ProfileId>,
    /// The names of extensions that do not go along: on another computer Chrome does not take those
    /// the person has put into it by hand, and of some the files are gone.
    #[serde(default)]
    pub lost_extensions: Vec<String>,
}

request!(
    ProfileExport,
    "profile_export",
    OPERATION,
    ProfileExportOutput
);

/// Tells what is in a file with profiles. Nothing changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileImportLook {
    pub path: String,
    #[serde(default)]
    pub password: Password,
}

/// What is in a file with profiles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileContents {
    /// It has a password, and nobody has given it yet: the rest is not known.
    pub is_locked: bool,
    pub made_at: i64,
    pub parts: BTreeSet<FilePart>,
    pub profiles: Vec<FileProfile>,
    /// How many proxies come along that are not here yet.
    pub new_routes: usize,
    /// The names of the extensions that are not here yet.
    pub new_extensions: Vec<String>,
}

/// A profile inside a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileProfile {
    pub id: ProfileId,
    pub name: ProfileName,
    /// `None`: it has a password of its own, which hides that.
    pub engine: Option<EngineId>,
    /// With what its browser has kept: cookies, history, sign-ins.
    pub has_data: bool,
    /// It is here already, so it does not come once more: two profiles with one fingerprint
    /// would tie their accounts together.
    pub is_here: bool,
    /// The one that is here is in the bin. It can be restored, or deleted for good to make room for
    /// the one in the file.
    #[serde(default)]
    pub is_in_trash: bool,
}

request!(ProfileImportLook, "profile_import_look", LOOK, FileContents);

/// Brings profiles out of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileImport {
    pub path: String,
    #[serde(default)]
    pub password: Password,
    /// Which of them.
    pub profile_ids: Vec<ProfileId>,
    /// What stays in the file.
    #[serde(default)]
    pub without: BTreeSet<FilePart>,
    /// Proxies from here instead of those in the file, given out in turn. A profile that has a
    /// password keeps the one behind it.
    #[serde(default)]
    pub route_ids: Vec<RouteId>,
    /// The group for all of them instead of those in the file.
    #[serde(default)]
    pub group_id: Option<GroupId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileImportOutput {
    pub profile_ids: Vec<ProfileId>,
    /// The names of extensions whose files are not in the file or not as they should be.
    #[serde(default)]
    pub lost_extensions: Vec<String>,
}

request!(
    ProfileImport,
    "profile_import",
    OPERATION,
    ProfileImportOutput
);
