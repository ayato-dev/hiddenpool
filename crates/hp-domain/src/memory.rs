//! Data that are never on the disk.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Whether this computer can keep the data of disposable profiles only in its memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InMemory {
    Yes,
    /// As soon as its driver is installed.
    NeedsDriver,
    /// As soon as its driver is a newer one. Another program has brought the old one and may use it.
    OldDriver,
    /// As soon as the computer has been started again: the driver has been installed since.
    NeedsRestart,
    /// The disk with the profiles does not let another one appear in a folder.
    No,
}
