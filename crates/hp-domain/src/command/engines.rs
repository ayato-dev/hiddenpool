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
    /// Downloads and installs a version, from where it stopped the last time.
    EngineInstall,
    "engine_install",
    DANGER
);
about_one_version!(
    /// Stops a download and keeps what has arrived.
    EnginePause,
    "engine_pause",
    WRITE
);
about_one_version!(
    /// Stops a download and deletes what has arrived.
    EngineCancel,
    "engine_cancel",
    WRITE
);
about_one_version!(
    /// Compares the files with those that were installed.
    EngineCheck,
    "engine_check",
    WRITE
);
about_one_version!(
    /// Deletes a version no profile is pinned to.
    EngineRemove,
    "engine_remove",
    DANGER
);
