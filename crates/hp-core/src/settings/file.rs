//! Reading and writing `settings.toml` (01 §13): a damaged file never stops the start.

use std::io::Write;
use std::path::{Path, PathBuf};

use hp_domain::Clock;
use hp_domain::clock::format_utc_compact;
use hp_domain::settings::{Correction, FileSettings};

use crate::error::CoreError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSettingsLoad {
    pub settings: FileSettings,
    /// Values that were out of range and now sit at their nearest bound.
    pub corrections: Vec<Correction>,
    /// Where an unreadable file was moved to; the defaults are in effect then.
    pub damaged_backup: Option<PathBuf>,
}

fn defaults(damaged_backup: Option<PathBuf>) -> FileSettingsLoad {
    FileSettingsLoad {
        settings: FileSettings::default(),
        corrections: Vec::new(),
        damaged_backup,
    }
}

fn parse(path: &Path) -> Result<(FileSettings, Vec<Correction>), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|e| format!("not UTF-8: {e}"))?;
    let value: serde_json::Value = toml::from_str(&text).map_err(|e| e.to_string())?;
    FileSettings::from_value(value).map_err(|e| e.to_string())
}

/// `settings.toml.damaged-<UTC>` next to the file, with a counter if the name is taken.
fn move_aside(path: &Path, clock: &dyn Clock) -> Option<PathBuf> {
    let stamp = format_utc_compact(clock.now_ms());
    let name = path.file_name()?.to_string_lossy().into_owned();
    for attempt in 0..100 {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let target = path.with_file_name(format!("{name}.damaged-{stamp}{suffix}"));
        if target.exists() {
            continue;
        }
        return match std::fs::rename(path, &target) {
            Ok(()) => Some(target),
            Err(e) => {
                tracing::warn!(error = %e, "cannot move the damaged settings file aside");
                None
            }
        };
    }
    None
}

/// Never fails: a missing file means defaults, an unreadable one is moved aside and replaced by
/// the defaults, unknown keys are ignored and ranged or enumerated values are brought to a valid one.
#[must_use]
pub fn load_file_settings(path: &Path, clock: &dyn Clock) -> FileSettingsLoad {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return defaults(None),
        Err(e) => {
            tracing::warn!(error = %e, "cannot inspect settings.toml, using the defaults");
            return defaults(None);
        }
        Ok(_) => {}
    }
    match parse(path) {
        Ok((settings, corrections)) => FileSettingsLoad {
            settings,
            corrections,
            damaged_backup: None,
        },
        Err(reason) => {
            tracing::warn!(%reason, "settings.toml is damaged, using the defaults");
            let backup = move_aside(path, clock);
            if backup.is_some()
                && let Err(e) = save_file_settings(path, &FileSettings::default())
            {
                tracing::warn!(error = %e, "cannot write the default settings.toml");
            }
            defaults(backup)
        }
    }
}

/// Writes a temporary file next to `path` and renames it over, so a crash leaves either the
/// old file or the new one.
pub fn save_file_settings(path: &Path, settings: &FileSettings) -> Result<(), CoreError> {
    let io_error = |source| CoreError::SettingsFile {
        path: path.to_path_buf(),
        source,
    };
    let text = toml::to_string_pretty(settings)?;
    let name = path
        .file_name()
        .map_or_else(|| "settings.toml".into(), |n| n.to_string_lossy());
    let temp = path.with_file_name(format!("{name}.tmp"));
    let mut file = std::fs::File::create(&temp).map_err(io_error)?;
    file.write_all(text.as_bytes()).map_err(io_error)?;
    file.sync_all().map_err(io_error)?;
    drop(file);
    std::fs::rename(&temp, path).map_err(io_error)
}
