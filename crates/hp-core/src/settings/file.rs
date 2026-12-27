//! Reading and writing `settings.toml` (01 §13): a damaged file never stops the start.

use std::io;
use std::path::{Path, PathBuf};

use hp_domain::Clock;
use hp_domain::clock::format_utc_compact;
use hp_domain::settings::{Correction, FileSettings};
use hp_platform::files::{self, patiently};

use crate::error::CoreError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSettingsLoad {
    pub settings: FileSettings,
    /// Values that were out of range and now sit at their nearest bound.
    pub corrections: Vec<Correction>,
    /// Where a file that makes no sense was moved to; the defaults are in effect then.
    pub damaged_backup: Option<PathBuf>,
    /// The file is there, and something holds it. The defaults are in effect, and nobody may write
    /// them over it.
    pub is_out_of_reach: bool,
}

fn defaults(damaged_backup: Option<PathBuf>) -> FileSettingsLoad {
    FileSettingsLoad {
        settings: FileSettings::default(),
        corrections: Vec::new(),
        damaged_backup,
        is_out_of_reach: false,
    }
}

/// `None`: there is no file yet.
fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    patiently(|| match std::fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        read => read.map(Some),
    })
}

fn parse(bytes: Vec<u8>) -> Result<(FileSettings, Vec<Correction>), String> {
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

/// Never fails: a missing file means defaults, one that makes no sense is moved aside and replaced by
/// the defaults, unknown keys are ignored and ranged or enumerated values are brought to a valid one.
#[must_use]
pub fn load_file_settings(path: &Path, clock: &dyn Clock) -> FileSettingsLoad {
    let bytes = match read(path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return defaults(None),
        Err(e) => {
            tracing::warn!(error = %e, "cannot read settings.toml, using the defaults");
            return FileSettingsLoad {
                is_out_of_reach: true,
                ..defaults(None)
            };
        }
    };
    match parse(bytes) {
        Ok((settings, corrections)) => FileSettingsLoad {
            settings,
            corrections,
            ..defaults(None)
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
    files::replace(path, text.as_bytes()).map_err(io_error)
}
