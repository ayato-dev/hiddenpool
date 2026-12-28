//! What the core has to know about the running program, and what follows from it: starting
//! with the system, the text for bug reports and the space the data takes.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use hp_domain::ProfileId;
use hp_domain::clock::format_utc_date;
use hp_domain::command::app::AutostartView;
use hp_domain::command::settings::GeneralSettingsView;
use hp_domain::command::system::{FolderKind, FolderUsage};
use hp_platform::PlatformError;
use hp_platform::installed::data_folders;
use hp_platform::instance::is_in_use;
use hp_platform::paths::{AppMode, DataRoots, canonical_root, data_dir_arguments};

/// The name of our entry among the programs that start with the system.
const AUTOSTART_NAME: &str = "HiddenPool";

/// The folder beside the browsers where a Mac has the copies that open profiles run from, each under
/// the id of its profile.
pub const OPEN: &str = "open.noindex";

/// Whether something in [`OPEN`] is such a copy. On its way out it has another id behind that of the
/// profile.
#[must_use]
pub fn is_browser_copy(name: &str) -> bool {
    let id = name.split('.').next().unwrap_or_default();
    id.parse::<ProfileId>().is_ok()
}

/// The program is leaving this computer: the system must not look for it any more.
pub fn forget_autostart() -> Result<(), PlatformError> {
    hp_platform::autostart::turn_off(AUTOSTART_NAME)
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

    /// Where files lie on their way from the network.
    pub(crate) fn downloads(&self) -> PathBuf {
        self.roots.data.join("downloads")
    }

    /// The command the system runs at sign-in; `None` in portable mode: its folder may be
    /// gone by then (08 §1.4).
    fn autostart_command(&self) -> Option<Vec<String>> {
        let DataRoots { mode, data, .. } = &self.roots;
        if *mode == AppMode::Portable {
            return None;
        }
        let mut command = vec![self.exe.display().to_string(), "--background".to_owned()];
        if let Some(folder) = mode.chosen_folder(data) {
            command.extend(data_dir_arguments(folder.display().to_string()));
        }
        Some(command)
    }

    /// Whether the program runs from the same folder with other data as well.
    pub(crate) fn is_another_open(&self) -> bool {
        let known = self.exe.parent().map(data_folders);
        let known = known.and_then(Result::ok).unwrap_or_default();
        // Ours may be among them under the name it had before.
        let mut now = known
            .iter()
            .filter_map(|data| canonical_root(data, false).ok());
        now.any(|data| data != self.roots.data && is_in_use(&data))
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
            enabled: hp_platform::autostart::is_on(AUTOSTART_NAME, &command)?,
        })
    }

    pub(crate) fn set_autostart(&self, enabled: bool) -> Result<AutostartView, PlatformError> {
        if let Some(command) = self.autostart_command() {
            if enabled {
                hp_platform::autostart::turn_on(AUTOSTART_NAME, &command)?;
            } else {
                hp_platform::autostart::turn_off(AUTOSTART_NAME)?;
            }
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

    /// The folders with the data. Those that do not exist yet are left out.
    #[must_use]
    pub fn folders(&self) -> Vec<(FolderKind, &Path)> {
        let roots = &self.roots;
        let folders = [
            (FolderKind::Data, &*roots.data),
            (FolderKind::Profiles, &*roots.profiles),
        ];
        let folders = folders.into_iter().filter(|(_, path)| path.is_dir());
        folders.collect()
    }

    /// Walks the folders, so it belongs on a blocking thread.
    pub(crate) fn storage_usage(&self) -> Vec<FolderUsage> {
        let roots = &self.roots;
        // The copies in it take no room of their own.
        let open = roots.components.join(OPEN);
        let usage = |(kind, path): (FolderKind, &Path)| FolderUsage {
            kind,
            path: path.display().to_string(),
            bytes: folder_size(path, &[&roots.profiles, &open]),
        };
        self.folders().into_iter().map(usage).collect()
    }
}

fn or_none(text: &str) -> String {
    if text.is_empty() { "none" } else { text }.to_owned()
}

fn without_user_name(path: &Path) -> String {
    const HOME: &str = if cfg!(windows) { "%USERPROFILE%" } else { "~" };
    match std::env::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf))
    {
        Some(rest) => Path::new(HOME).join(rest).display().to_string(),
        None => path.display().to_string(),
    }
}

/// `20261213T101530Z-42.txt`: anything else is of the person.
#[must_use]
pub fn is_crash_report(name: &str) -> bool {
    let name = name.strip_suffix(".txt");
    let parts = name.and_then(|name| name.split_once("Z-"));
    parts.is_some_and(|(time, pid)| time.len() == 15 && pid.parse::<u32>().is_ok())
}

/// The crash reports in `dir`, the oldest first: their names start with the UTC time.
#[must_use]
pub fn crash_reports(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut reports: Vec<_> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_str().is_some_and(is_crash_report))
        .map(|entry| entry.path())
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
