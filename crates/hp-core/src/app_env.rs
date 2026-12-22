//! What the core has to know about the running program, and what follows from it: starting
//! with Windows, the text for bug reports and the space the data takes.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use hp_domain::clock::format_utc_date;
use hp_domain::command::app::AutostartView;
use hp_domain::command::settings::GeneralSettingsView;
use hp_domain::command::system::{FolderKind, FolderUsage};
use hp_platform::PlatformError;
use hp_platform::paths::{AppMode, DataRoots};

/// The name of our entry among the programs that start with Windows.
const AUTOSTART_NAME: &str = "HiddenPool";

/// The program is leaving this computer: Windows must not look for it any more.
pub fn forget_autostart() -> Result<(), PlatformError> {
    hp_platform::autostart::write(AUTOSTART_NAME, None)
}

#[derive(Debug, Clone)]
pub struct AppEnv {
    pub exe: PathBuf,
    pub roots: DataRoots,
    pub version: &'static str,
    /// Empty when the build does not know it.
    pub commit: &'static str,
    /// Unix milliseconds, if the build knows them.
    pub built_at: Option<i64>,
}

impl AppEnv {
    /// `0.1.0, 3f6691e, 2026-12-22`, as far as the build knows.
    #[must_use]
    pub fn full_version(&self) -> String {
        let commit = (!self.commit.is_empty()).then(|| self.commit.to_owned());
        [
            Some(self.version.to_owned()),
            commit,
            self.built_at.map(format_utc_date),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
    }

    /// The command Windows runs at sign-in; `None` in portable mode, which leaves no traces in
    /// the system (08 §1.4).
    fn autostart_command(&self) -> Option<String> {
        let exe = self.exe.display();
        match self.roots.mode {
            AppMode::Installed => Some(format!("\"{exe}\" --background")),
            AppMode::CustomDir => Some(format!(
                "\"{exe}\" --background --data-dir \"{}\"",
                self.roots.data.display()
            )),
            AppMode::Portable => None,
        }
    }

    pub(crate) fn autostart(&self) -> Result<AutostartView, PlatformError> {
        let Some(command) = self.autostart_command() else {
            return Ok(AutostartView {
                available: false,
                enabled: false,
            });
        };
        Ok(AutostartView {
            available: true,
            // An entry with another path belongs to another copy of the program.
            enabled: hp_platform::autostart::read(AUTOSTART_NAME)?.as_ref() == Some(&command),
        })
    }

    pub(crate) fn set_autostart(&self, enabled: bool) -> Result<AutostartView, PlatformError> {
        if let Some(command) = self.autostart_command() {
            let command = enabled.then_some(command.as_str());
            hp_platform::autostart::write(AUTOSTART_NAME, command)?;
        }
        self.autostart()
    }

    /// The text for a bug report. Paths under the home folder lose the name of the person.
    pub(crate) fn report(&self, settings: &GeneralSettingsView) -> String {
        let corrections: Vec<String> = settings
            .corrections
            .iter()
            .map(|fix| format!("{} = {}", fix.key, fix.value))
            .collect();
        let last_crash = crash_reports(&self.roots.crash_reports())
            .pop()
            .and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()));
        let rows = [
            ("HiddenPool", self.full_version()),
            ("System", hp_platform::os::description()),
            ("Mode", format!("{:?}", self.roots.mode)),
            ("Data folder", without_user_name(&self.roots.data)),
            ("Log level", format!("{:?}", settings.file.log.level)),
            ("Corrected settings", or_none(&corrections.join(", "))),
            (
                "Last crash report",
                or_none(&last_crash.unwrap_or_default()),
            ),
        ];
        rows.iter().fold(String::new(), |mut text, (name, value)| {
            // Writing into a String cannot fail.
            let _ = writeln!(text, "{name}: {value}");
            text
        })
    }

    /// Walks the folders, so it belongs on a blocking thread.
    pub(crate) fn storage_usage(&self) -> Vec<FolderUsage> {
        let roots = &self.roots;
        let mut counted = HashSet::from([
            roots.data.clone(),
            roots.profiles.clone(),
            roots.components.clone(),
        ]);
        [
            (FolderKind::Data, &roots.data),
            (FolderKind::Profiles, &roots.profiles),
            (FolderKind::Components, &roots.components),
        ]
        .into_iter()
        // The same folder under a second kind has been counted already.
        .filter(|(_, path)| counted.remove(*path) && path.is_dir())
        .map(|(kind, path)| FolderUsage {
            kind,
            path: path.display().to_string(),
            bytes: folder_size(path, &[&roots.data, &roots.profiles, &roots.components]),
        })
        .collect()
    }
}

fn or_none(text: &str) -> String {
    if text.is_empty() { "none" } else { text }.to_owned()
}

fn without_user_name(path: &Path) -> String {
    match std::env::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf))
    {
        Some(rest) => Path::new("%USERPROFILE%").join(rest).display().to_string(),
        None => path.display().to_string(),
    }
}

/// The crash reports in `dir`, the oldest first: their names start with the UTC time.
#[must_use]
pub fn crash_reports(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut reports: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|x| x == "txt"))
        .collect();
    reports.sort();
    reports
}

/// The size of the files under `root`. Links are not followed, folders from `others` are
/// counted on their own, and what cannot be read counts as empty.
pub(crate) fn folder_size(root: &Path, others: &[&PathBuf]) -> u64 {
    let mut total = 0;
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            // For a link these are the data of the link itself, not of its target.
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let path = entry.path();
            if metadata.is_file() {
                total += metadata.len();
            } else if metadata.is_dir() && !others.contains(&&path) {
                pending.push(path);
            }
        }
    }
    total
}
