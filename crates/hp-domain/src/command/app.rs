//! Commands about the application itself: starting with Windows and quitting.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Ack, CommandKind, CommandMeta, Request};

/// Whether the application starts when the person signs in to Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AutostartView {
    /// `false` in portable mode, which leaves no traces in the system (08 §1.4).
    pub available: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppAutostartGet {}

impl Request for AppAutostartGet {
    const NAME: &'static str = "app_autostart_get";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = AutostartView;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppAutostartSet {
    pub enabled: bool,
}

impl Request for AppAutostartSet {
    const NAME: &'static str = "app_autostart_set";
    const META: CommandMeta = CommandMeta::immediate(false);
    type Output = AutostartView;
}

/// Quits the application by the rules of 01 §9.4.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppQuit {}

impl Request for AppQuit {
    const NAME: &'static str = "app_quit";
    const META: CommandMeta = CommandMeta {
        kind: CommandKind::Operation,
        ..CommandMeta::immediate(false)
    };
    type Output = Ack;
}
