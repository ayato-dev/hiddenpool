//! Commands of the general settings (named after the pattern of `settings_network_get`, 03).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{CommandMeta, Request};
use crate::settings::{Correction, FileSettings, Settings};

/// Both halves of the general settings: `settings.toml` and the database keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GeneralSettingsView {
    pub file: FileSettings,
    pub db: Settings,
    /// Grows on every change; matches `CoreEvent::SettingsChanged`.
    pub revision: u64,
    /// Values brought into range when `settings.toml` was read or saved.
    pub corrections: Vec<Correction>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SettingsGeneralGet {}

impl Request for SettingsGeneralGet {
    const NAME: &'static str = "settings_general_get";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = GeneralSettingsView;
}

/// A patch of either half: only the keys that are given change, nested objects merge. The
/// shape of each half is checked by the settings service, which answers `VALIDATION_ERROR`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SettingsGeneralSet {
    pub file: Option<Value>,
    pub db: Option<Value>,
}

impl Request for SettingsGeneralSet {
    const NAME: &'static str = "settings_general_set";
    const META: CommandMeta = CommandMeta::immediate(false);
    type Output = GeneralSettingsView;
}
