//! Application settings: database keys (`Settings`) and the `settings.toml` shape
//! (`FileSettings`). Parsing TOML and file I/O live in `hp-core`.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::error::{ErrorCode, HasErrorCode};

/// Allowed values of `trash.retention_days`; `None` keeps the trash forever.
const RETENTION_DAYS: [u16; 4] = [1, 7, 30, 90];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    #[error("invalid settings: {0}")]
    Invalid(String),
}

impl HasErrorCode for SettingsError {
    fn code(&self) -> ErrorCode {
        ErrorCode::ValidationError
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DirectPolicy {
    Allow,
    #[default]
    Ask,
    Deny,
}

/// Settings stored in the database `setting` table. Only differences from the defaults are
/// stored; keys are dotted strings in the database and in JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one field per independent database key"
)]
pub struct Settings {
    #[serde(rename = "mcp.enabled")]
    pub mcp_enabled: bool,
    #[serde(rename = "launch.direct_policy")]
    pub launch_direct_policy: DirectPolicy,
    /// 1, 7, 30 or 90 days; `None` means never purge.
    #[serde(rename = "trash.retention_days")]
    pub trash_retention_days: Option<u16>,
    #[serde(rename = "backup.daily")]
    pub backup_daily: bool,
    #[serde(rename = "updates.auto_check")]
    pub updates_auto_check: bool,
    #[serde(rename = "updates.skipped_version")]
    pub updates_skipped_version: Option<String>,
    #[serde(rename = "index.auto_refresh")]
    pub index_auto_refresh: bool,
    #[serde(rename = "index.extra_urls")]
    pub index_extra_urls: Vec<String>,
    #[serde(rename = "index.testing_channel")]
    pub index_testing_channel: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mcp_enabled: false,
            launch_direct_policy: DirectPolicy::Ask,
            trash_retention_days: Some(30),
            backup_daily: true,
            updates_auto_check: true,
            updates_skipped_version: None,
            index_auto_refresh: true,
            index_extra_urls: Vec::new(),
            index_testing_channel: false,
        }
    }
}

fn to_map<T: Serialize>(value: &T) -> Map<String, Value> {
    match serde_json::to_value(value) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

impl Settings {
    /// Keys whose value differs from the default, as stored in the database.
    #[must_use]
    pub fn diff_from_default(&self) -> BTreeMap<String, Value> {
        let defaults = to_map(&Self::default());
        to_map(self)
            .into_iter()
            .filter(|(key, value)| defaults.get(key) != Some(value))
            .collect()
    }

    /// Builds settings from stored `(key, value)` rows; unknown keys are ignored so a database
    /// written by a newer minor version still loads.
    pub fn from_entries(
        entries: impl IntoIterator<Item = (String, Value)>,
    ) -> Result<Self, SettingsError> {
        let map: Map<String, Value> = entries.into_iter().collect();
        let settings: Self = serde_json::from_value(Value::Object(map))
            .map_err(|e| SettingsError::Invalid(e.to_string()))?;
        settings.validate()?;
        Ok(settings)
    }

    pub fn validate(&self) -> Result<(), SettingsError> {
        match self.trash_retention_days {
            Some(days) if !RETENTION_DAYS.contains(&days) => Err(SettingsError::Invalid(format!(
                "trash.retention_days must be one of {RETENTION_DAYS:?} or null, got {days}"
            ))),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    Ru,
    En,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub language: Language,
    pub theme: Theme,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Unset until the first window close asks the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub close_to_tray: Option<bool>,
    pub keep_browsers_on_exit: bool,
}

/// Empty means "inside the data root".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PathSettings {
    pub profiles_dir: String,
    pub components_dir: String,
}

/// Argon2id parameters calibrated for this computer (09 §3.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfCalibration {
    pub kdf_m_kib: u32,
    pub kdf_t: u32,
    pub kdf_p: u32,
    pub kdf_measured_ms: u32,
    pub kdf_cpu: String,
    /// RFC 3339.
    pub kdf_measured_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpFileSettings {
    pub start_app_for_stdio: bool,
}

impl Default for McpFileSettings {
    fn default() -> Self {
        Self {
            start_app_for_stdio: true,
        }
    }
}

/// A negative or oversized number must be clamped later, not fail the whole file.
fn lenient_u32<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let value = i64::deserialize(deserializer)?;
    Ok(u32::try_from(value.max(0)).unwrap_or(u32::MAX))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    #[serde(deserialize_with = "lenient_u32")]
    pub parallel_launches: u32,
    #[serde(deserialize_with = "lenient_u32")]
    pub parallel_route_starts: u32,
    #[serde(deserialize_with = "lenient_u32")]
    pub parallel_checks: u32,
    #[serde(deserialize_with = "lenient_u32")]
    pub parallel_downloads: u32,
    #[serde(deserialize_with = "lenient_u32")]
    pub launch_pause_seconds: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            parallel_launches: 4,
            parallel_route_starts: 8,
            parallel_checks: 16,
            parallel_downloads: 2,
            launch_pause_seconds: 0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogSettings {
    pub level: LogLevel,
}

/// The shape of `settings.toml` (01 §13). Unknown keys are ignored when reading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileSettings {
    pub format: u32,
    pub ui: UiSettings,
    pub app: AppSettings,
    pub paths: PathSettings,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_crypto: Option<KdfCalibration>,
    pub mcp: McpFileSettings,
    pub limits: Limits,
    pub log: LogSettings,
}

impl Default for FileSettings {
    fn default() -> Self {
        Self {
            format: 1,
            ui: UiSettings::default(),
            app: AppSettings::default(),
            paths: PathSettings::default(),
            profile_crypto: None,
            mcp: McpFileSettings::default(),
            limits: Limits::default(),
            log: LogSettings::default(),
        }
    }
}

/// A value that was brought into range, for the log and the settings screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Correction {
    pub key: String,
    /// The value now in effect.
    pub value: String,
}

fn clamp_field(
    key: &str,
    field: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    fixes: &mut Vec<Correction>,
) {
    let clamped = (*field).clamp(*range.start(), *range.end());
    if clamped != *field {
        *field = clamped;
        fixes.push(Correction {
            key: key.to_owned(),
            value: clamped.to_string(),
        });
    }
}

impl FileSettings {
    /// Brings every ranged value to its nearest bound and lists what changed, in file order.
    #[must_use]
    pub fn clamped(mut self) -> (Self, Vec<Correction>) {
        let mut fixes = Vec::new();
        let limits = &mut self.limits;
        clamp_field(
            "limits.parallel_launches",
            &mut limits.parallel_launches,
            1..=16,
            &mut fixes,
        );
        clamp_field(
            "limits.parallel_route_starts",
            &mut limits.parallel_route_starts,
            1..=32,
            &mut fixes,
        );
        clamp_field(
            "limits.parallel_checks",
            &mut limits.parallel_checks,
            1..=64,
            &mut fixes,
        );
        clamp_field(
            "limits.parallel_downloads",
            &mut limits.parallel_downloads,
            1..=4,
            &mut fixes,
        );
        clamp_field(
            "limits.launch_pause_seconds",
            &mut limits.launch_pause_seconds,
            0..=60,
            &mut fixes,
        );
        (self, fixes)
    }
}
