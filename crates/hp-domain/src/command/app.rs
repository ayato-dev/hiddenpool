//! Commands about the application itself: starting with Windows and quitting.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Ack, CommandKind, CommandMeta, Request};

/// Whether the application starts when the person signs in to Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AutostartView {
    /// `false` in portable mode: its folder may be gone at the next sign-in (08 §1.4).
    pub available: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppAutostartGet {}

request!(
    AppAutostartGet,
    "app_autostart_get",
    CommandMeta::immediate(true),
    AutostartView
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppAutostartSet {
    pub enabled: bool,
}

request!(
    AppAutostartSet,
    "app_autostart_set",
    CommandMeta::immediate(false),
    AutostartView
);

/// Quits the application by the rules of 01 §9.4.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppQuit {}

request!(
    AppQuit,
    "app_quit",
    CommandMeta {
        kind: CommandKind::Operation,
        ..CommandMeta::immediate(false)
    },
    Ack
);
