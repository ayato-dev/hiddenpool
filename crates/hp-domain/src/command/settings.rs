//! Commands of the general settings (named after the pattern of `settings_network_get`, 03).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{CommandKind, CommandMeta, LimiterClass, Request, TargetKind};
use crate::settings::{Correction, FileSettings, Settings};

const fn meta(read_only: bool) -> CommandMeta {
    CommandMeta {
        read_only,
        dangerous: false,
        kind: CommandKind::Immediate,
        target: TargetKind::None,
        limiter: LimiterClass::None,
        ui_only: false,
    }
}

/// Both halves of the general settings: `settings.toml` and the database keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneralSettingsView {
    pub file: FileSettings,
    pub db: Settings,
    /// Grows on every change; matches `CoreEvent::SettingsChanged`.
    pub revision: u64,
    /// Values brought into range when `settings.toml` was read or saved.
    pub corrections: Vec<Correction>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsGeneralGet {}

impl Request for SettingsGeneralGet {
    const NAME: &'static str = "settings_general_get";
    const META: CommandMeta = meta(true);
    type Output = GeneralSettingsView;
}

/// A patch of either half: only the keys that are given change, nested objects merge. The
/// shape of each half is checked by the settings service, which answers `VALIDATION_ERROR`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsGeneralSet {
    pub file: Option<Value>,
    pub db: Option<Value>,
}

impl Request for SettingsGeneralSet {
    const NAME: &'static str = "settings_general_set";
    const META: CommandMeta = meta(false);
    type Output = GeneralSettingsView;
}
