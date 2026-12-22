//! Commands of the browsers (06 §7.10). Work goes on after the answer: `engine_list` tells how
//! far it is, and `CoreEvent::EnginesChanged` when to look.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Ack, CommandMeta, Request};
use crate::engine::EngineVersion;
use crate::profile::EngineId;

const WRITE: CommandMeta = CommandMeta::immediate(false);
/// Fills the disk with gigabytes or frees it of them.
const DANGER: CommandMeta = CommandMeta {
    dangerous: true,
    ..WRITE
};

/// Lists the browsers profiles can use, their versions, and which of them are installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EngineList {}

impl Request for EngineList {
    const NAME: &'static str = "engine_list";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = Vec<EngineVersion>;
}

macro_rules! about_one_version {
    ($(#[$meta:meta])* $name:ident, $command:literal, $kind:expr) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        pub struct $name {
            pub engine: EngineId,
            pub version: String,
        }

        impl Request for $name {
            const NAME: &'static str = $command;
            const META: CommandMeta = $kind;
            type Output = Ack;
        }
    };
}

about_one_version!(
    /// Downloads and installs a version of a browser, several hundred megabytes, from where it
    /// stopped the last time.
    EngineInstall,
    "engine_install",
    DANGER
);
about_one_version!(
    /// Stops the download of a browser and keeps what has arrived.
    EnginePause,
    "engine_pause",
    WRITE
);
about_one_version!(
    /// Stops the download of a browser and deletes what has arrived.
    EngineCancel,
    "engine_cancel",
    WRITE
);
about_one_version!(
    /// Compares the files of an installed browser with what they should be.
    EngineCheck,
    "engine_check",
    WRITE
);
about_one_version!(
    /// Deletes a version of a browser that no profile needs.
    EngineRemove,
    "engine_remove",
    DANGER
);
