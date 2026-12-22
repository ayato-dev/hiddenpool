//! What keeps the program and its data in order: copies of the database (08 §2.11) and newer
//! versions of the program (08 §7).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Ack, CommandMeta, Request};
use crate::backup::Copy;
use crate::update::UpdateState;

const FOR_THE_WINDOW: CommandMeta = CommandMeta {
    ui_only: true,
    ..CommandMeta::immediate(false).slow()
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

/// Lists the copies of the database, the latest first. The data of the browsers are not in
/// them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BackupList {}

request!(
    BackupList,
    "backup_list",
    CommandMeta::immediate(true),
    Vec<Copy>
);

/// Makes a copy of the database now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BackupMake {}

request!(
    BackupMake,
    "backup_make",
    CommandMeta::immediate(false).slow(),
    Ack
);

/// Puts a copy in the place of the database. The program ends for that and starts again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BackupRestore {
    /// Of the copy.
    pub name: String,
}

request!(BackupRestore, "backup_restore", FOR_THE_WINDOW, Ack);

/// Tells whether there is a newer version, as far as that is known.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateStatus {}

request!(
    UpdateStatus,
    "update_status",
    CommandMeta::immediate(true),
    UpdateState
);

/// Looks for a newer version now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateCheck {}

request!(UpdateCheck, "update_check", FOR_THE_WINDOW, UpdateState);

/// Brings the newer version and puts it in the place of this one when all browsers are closed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateInstall {}

request!(UpdateInstall, "update_install", FOR_THE_WINDOW, Ack);

/// Leaves the newer version alone. `skip`: and does not speak of it any more.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateCancel {
    #[serde(default)]
    pub skip: bool,
}

request!(UpdateCancel, "update_cancel", FOR_THE_WINDOW, Ack);
