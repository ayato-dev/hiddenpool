//! Profiles in one file, to take them to another computer (08 §4). The file may have passwords
//! in it, so only the window makes and reads it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{CommandKind, CommandMeta, Request};
use crate::id::ProfileId;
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

macro_rules! request {
    ($ty:ty, $name:literal, $meta:expr, $output:ty) => {
        impl Request for $ty {
            const NAME: &'static str = $name;
            const META: CommandMeta = $meta;
            type Output = $output;
        }
    };
}

/// Writes profiles into a file with everything they need. A profile that has a password goes as
/// it is, sealed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileExport {
    pub profile_ids: Vec<ProfileId>,
    /// A file that is there already is replaced.
    pub path: String,
    /// With it the file has everything: the data of the browsers and the passwords of the
    /// proxies. Without it only the settings go, and nobody can sign in with them.
    #[serde(default)]
    pub password: Password,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileExportOutput {
    pub count: usize,
    pub bytes: u64,
    /// Those that were open: their data could not go along.
    pub without_data: Vec<ProfileId>,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileImportOutput {
    pub profile_ids: Vec<ProfileId>,
}

request!(
    ProfileImport,
    "profile_import",
    OPERATION,
    ProfileImportOutput
);
