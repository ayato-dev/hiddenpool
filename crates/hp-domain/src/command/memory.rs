//! Commands about data that are only in the memory of the computer (09 §8).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{CommandMeta, Request};
use crate::memory::InMemory;

const FOR_THE_PERSON: CommandMeta = CommandMeta {
    ui_only: true,
    ..CommandMeta::immediate(true)
};

/// Tells whether the data of disposable profiles never reach the disk here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryStatus {}

request!(MemoryStatus, "memory_status", FOR_THE_PERSON, InMemory);

/// Downloads the driver that is needed for it and starts its installer. Windows asks the person for
/// the rights of an administrator. Whoever says no there is told that the driver is still needed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryInstallDriver {}

request!(
    MemoryInstallDriver,
    "memory_install_driver",
    CommandMeta {
        read_only: false,
        ..FOR_THE_PERSON.slow()
    },
    InMemory
);
