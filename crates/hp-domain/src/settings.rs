//! Application settings: database keys (`Settings`) and the `settings.toml` shape
//! (`FileSettings`). Parsing TOML and file I/O live in `hp-core`.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};

use crate::RouteId;
use crate::error::{ErrorCode, HasErrorCode};

/// How many monitors have their window placement remembered.
pub const MAX_WINDOW_PLACEMENTS: usize = 8;
/// The smallest window the interface is laid out for (07 §2.1).
pub const MIN_WINDOW_SIZE: (u32, u32) = (960, 600);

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DirectPolicy {
    Allow,
    #[default]
    Ask,
    Deny,
}

/// Settings stored in the database `setting` table. Only differences from the defaults are
/// stored; keys are dotted strings in the database and in JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one field per independent database key"
)]
pub struct Settings {
    #[serde(rename = "mcp.enabled")]
    pub mcp_enabled: bool,
    /// Where agents with an address of ours come in. Their settings know it by heart.
    #[serde(rename = "mcp.port")]
    pub mcp_port: u16,
    #[serde(rename = "launch.direct_policy")]
    pub launch_direct_policy: DirectPolicy,
    /// The proxy the program itself downloads through; `None` means straight.
    #[serde(rename = "network.app_route")]
    pub network_app_route: Option<RouteId>,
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
            mcp_port: 47811,
            launch_direct_policy: DirectPolicy::Ask,
            network_app_route: None,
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

/// Merges `patch` into `base`: objects merge key by key, anything else replaces the value,
/// `null` included (`trash.retention_days: null` means "never purge", not "unset").
fn merge_patch(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            for (key, value) in patch {
                match base.get_mut(key) {
                    Some(slot) => merge_patch(slot, value),
                    None => {
                        base.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (slot, value) => *slot = value.clone(),
    }
}

fn merged_with<T: Serialize>(current: &T, patch: &Value) -> Result<Value, SettingsError> {
    if !patch.is_object() {
        return Err(SettingsError::Invalid(
            "the settings to change must be a JSON object".to_owned(),
        ));
    }
    let mut value =
        serde_json::to_value(current).map_err(|e| SettingsError::Invalid(e.to_string()))?;
    merge_patch(&mut value, patch);
    Ok(value)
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

    /// These settings with `patch` merged in (see [`merge_patch`]), validated.
    pub fn patched(&self, patch: &Value) -> Result<Self, SettingsError> {
        let merged: Self = serde_json::from_value(merged_with(self, patch)?)
            .map_err(|e| SettingsError::Invalid(e.to_string()))?;
        merged.validate()?;
        Ok(merged)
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    Ru,
    En,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct UiSettings {
    pub language: Language,
    pub theme: Theme,
    pub sounds: bool,
    /// Where the window was last on each monitor, the most recent first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<WindowPlacement>,
    pub profiles: ProfileListSettings,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            language: Language::System,
            theme: Theme::System,
            sounds: true,
            windows: Vec::new(),
            profiles: ProfileListSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ListOrder {
    #[default]
    Name,
    /// The latest first.
    Launched,
    /// The latest first.
    Created,
    /// As the stages stand in their list.
    Stage,
}

/// How the list of profiles is shown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ProfileListSettings {
    /// One line for each profile, with columns.
    pub dense: bool,
    pub order: ListOrder,
    /// The texts of searches worth keeping.
    pub saved_searches: Vec<String>,
}

/// Where the main window was on one monitor, in logical pixels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowPlacement {
    /// A stable name of the monitor.
    pub display: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct AppSettings {
    /// Unset until the first window close asks the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub close_to_tray: Option<bool>,
    pub keep_browsers_on_exit: bool,
}

/// Empty means "inside the data root".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct PathSettings {
    pub profiles_dir: String,
    pub components_dir: String,
}

/// Argon2id parameters calibrated for this computer (09 §3.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KdfCalibration {
    pub kdf_m_kib: u32,
    pub kdf_t: u32,
    pub kdf_p: u32,
    pub kdf_measured_ms: u32,
    pub kdf_cpu: String,
    /// RFC 3339.
    pub kdf_measured_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct LogSettings {
    pub level: LogLevel,
}

/// The shape of `settings.toml` (01 §13). Unknown keys are ignored when reading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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

/// An out-of-set value of an enum key is dropped, so the key takes its default; one typo must
/// not cost the whole file (01 §13).
fn fix_enum<T>(root: &mut Value, section: &str, key: &str, fixes: &mut Vec<Correction>)
where
    T: Default + Serialize + serde::de::DeserializeOwned,
{
    let table = section
        .split('.')
        .try_fold(root, |table, name| table.get_mut(name));
    let Some(table) = table.and_then(Value::as_object_mut) else {
        return;
    };
    let Some(current) = table.get(key) else {
        return;
    };
    if serde_json::from_value::<T>(current.clone()).is_ok() {
        return;
    }
    table.remove(key);
    let value = match serde_json::to_value(T::default()) {
        Ok(Value::String(text)) => text,
        _ => String::new(),
    };
    fixes.push(Correction {
        key: format!("{section}.{key}"),
        value,
    });
}

/// Remembered window places are a convenience: a damaged entry is dropped instead of costing
/// the whole file.
fn fix_windows(root: &mut Value, fixes: &mut Vec<Correction>) {
    let Some(ui) = root.get_mut("ui").and_then(Value::as_object_mut) else {
        return;
    };
    let Some(windows) = ui.remove("windows") else {
        return;
    };
    let entries = match &windows {
        Value::Array(entries) => entries.as_slice(),
        _ => &[],
    };
    let kept: Vec<WindowPlacement> = entries
        .iter()
        .filter_map(|entry| serde_json::from_value(entry.clone()).ok())
        .take(MAX_WINDOW_PLACEMENTS)
        .map(|place: WindowPlacement| WindowPlacement {
            width: place.width.max(MIN_WINDOW_SIZE.0),
            height: place.height.max(MIN_WINDOW_SIZE.1),
            ..place
        })
        .collect();
    let fixed = json!(kept);
    if fixed != windows {
        fixes.push(Correction {
            key: "ui.windows".to_owned(),
            value: kept.len().to_string(),
        });
    }
    ui.insert("windows".to_owned(), fixed);
}

impl FileSettings {
    /// Builds the settings from a parsed `settings.toml` or from a merged patch: out-of-set
    /// enum values and out-of-range numbers are brought to a valid value and listed. Only a
    /// value of the wrong type fails.
    pub fn from_value(mut root: Value) -> Result<(Self, Vec<Correction>), SettingsError> {
        let mut fixes = Vec::new();
        fix_enum::<Language>(&mut root, "ui", "language", &mut fixes);
        fix_enum::<Theme>(&mut root, "ui", "theme", &mut fixes);
        fix_enum::<ListOrder>(&mut root, "ui.profiles", "order", &mut fixes);
        fix_enum::<LogLevel>(&mut root, "log", "level", &mut fixes);
        fix_windows(&mut root, &mut fixes);
        let settings: Self =
            serde_json::from_value(root).map_err(|e| SettingsError::Invalid(e.to_string()))?;
        let (settings, clamped) = settings.clamped();
        fixes.extend(clamped);
        Ok((settings, fixes))
    }

    /// These settings with `patch` merged in, corrected as in [`Self::from_value`]. `paths` and
    /// `profile_crypto` cannot be changed this way: they move with `storage_move` and the
    /// calibration of the profile cipher (01 §13, 08 §1.6).
    pub fn patched(&self, patch: &Value) -> Result<(Self, Vec<Correction>), SettingsError> {
        let (merged, fixes) = Self::from_value(merged_with(self, patch)?)?;
        if merged.paths != self.paths || merged.profile_crypto != self.profile_crypto {
            return Err(SettingsError::Invalid(
                "paths.* and profile_crypto cannot be changed here".to_owned(),
            ));
        }
        Ok((merged, fixes))
    }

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
