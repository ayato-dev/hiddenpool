//! What the installer asks the program about (08 §6.3, §6.4): whether it runs, and to take its
//! traces away before it goes. On a Mac there is no installer: the program does it itself.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use hp_core::load_file_settings;
use hp_domain::{ProfileId, SystemClock};
use hp_platform::instance::InstanceLock;
use hp_platform::keychain::SystemKeychain;
use hp_platform::process::{Identity, running_from};

use crate::args::Args;
use crate::output::{err, out};
use crate::paths::{instance_of, resolve_existing_root};

/// Somebody works with the program, so its files must stay.
const RUNS: u8 = 3;
/// Beside the program.
pub const UNINSTALLER: &str = "uninstall.exe";
/// Beside the program too: here the uninstaller finds what has stayed of the data.
const LEFT: &str = "left.txt";
/// So many places are told: there is no room for more.
const MOST_TOLD: usize = 3;

/// Answers the installer: 0 when nobody uses the program.
pub fn status(args: &Args) -> anyhow::Result<ExitCode> {
    let Some(data) = resolve_existing_root(args)? else {
        return Ok(ExitCode::SUCCESS);
    };
    Ok(match InstanceLock::try_acquire(&data)? {
        Some(_) => ExitCode::SUCCESS,
        None => ExitCode::from(RUNS),
    })
}

/// Whether the program in this `folder` does something without its window: for a browser that
/// stayed open or for an agent. Windows does not delete a program that runs.
pub fn is_at_work(folder: &Path) -> bool {
    let own = std::process::id();
    running_from(folder).any(|one| is_at_work_there(&one, own))
}

/// The one that asks and the uninstaller that waits for the answer may run from there.
fn is_at_work_there(one: &Identity, own: u32) -> bool {
    one.pid != own && one.program.file_name() != Some(OsStr::new(UNINSTALLER))
}

/// Before the files of the program go. Tells what it could not delete.
pub fn clean_up(args: &Args, remove_data: bool) -> anyhow::Result<ExitCode> {
    let status = status(args)?;
    if status != ExitCode::SUCCESS {
        return Ok(status);
    }
    let exe = std::env::current_exe()?;
    // A Mac lets such files go.
    if cfg!(windows) && exe.parent().is_some_and(is_at_work) {
        return Ok(ExitCode::from(RUNS));
    }
    // It would start a program that is not there any more.
    if let Err(error) = hp_core::forget_autostart() {
        err(&format!("HiddenPool: {error}"));
    }
    #[cfg(target_os = "macos")]
    hp_platform::desktop::forget_notes();
    let Some(data) = resolve_existing_root(args)?.filter(|_| remove_data) else {
        return Ok(ExitCode::SUCCESS);
    };
    if let Err(error) = hp_store::forget_key(&SystemKeychain, &instance_of(&data)?) {
        err(&format!("HiddenPool: {error}"));
    }
    let mut left = places(&data);
    left.retain(|place| {
        let removed = remove(place);
        if let Err(error) = &removed {
            err(&format!("HiddenPool: {error}"));
            out(&place.display().to_string());
        }
        removed.is_err()
    });
    if left.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    if cfg!(windows) {
        let told = told(&left);
        let told: Vec<u8> = told.encode_utf16().flat_map(u16::to_le_bytes).collect();
        std::fs::write(exe.with_file_name(LEFT), told)?;
    }
    Ok(ExitCode::FAILURE)
}

/// The folders to delete, `data` last: it tells where the others are.
pub fn places(data: &Path) -> Vec<PathBuf> {
    let settings = load_file_settings(&data.join("settings.toml"), &SystemClock).settings;
    let mut places = Vec::new();
    // The person has chosen these folders, so there may be something else in them.
    let moved = |folder: &str| (!folder.is_empty()).then(|| PathBuf::from(folder));
    if let Some(folder) = moved(&settings.paths.profiles_dir) {
        places.extend(ours(&folder, is_of_profile));
    }
    if let Some(folder) = moved(&settings.paths.components_dir) {
        places.extend(ours(&folder, |name| {
            [hp_core::ENGINES, "tools"].contains(&name)
        }));
    }
    places.push(data.to_path_buf());
    places
}

/// What is `left`, for the person: each place on a line of its own.
pub fn told(left: &[PathBuf]) -> String {
    let first = left.iter().take(MOST_TOLD);
    let mut lines: Vec<_> = first.map(|place| place.display().to_string()).collect();
    if left.len() > MOST_TOLD {
        lines.push("\u{2026}".to_owned());
    }
    lines.join("\n")
}

fn ours(folder: &Path, is_ours: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_name().to_str().is_some_and(&is_ours))
        .map(|entry| entry.path())
        .collect()
}

fn is_of_profile(name: &str) -> bool {
    let id = name.split('.').next().unwrap_or_default();
    name == ".purge" || id.parse::<ProfileId>().is_ok()
}

fn remove(place: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(place) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use hp_core::save_file_settings;
    use hp_domain::settings::FileSettings;

    use super::*;

    #[test]
    fn only_our_folders_are_taken_out_of_a_folder_of_the_person() {
        let folder = tempfile::tempdir().unwrap();
        let id = ProfileId::new();
        let own = [id.to_string(), format!("{id}.sealed"), ".purge".to_owned()];
        for name in own
            .iter()
            .map(String::as_str)
            .chain(["Photos", "notes.txt"])
        {
            std::fs::create_dir(folder.path().join(name)).unwrap();
        }
        let mut found = ours(folder.path(), is_of_profile);
        found.sort();
        let mut wanted: Vec<_> = own.iter().map(|name| folder.path().join(name)).collect();
        wanted.sort();
        assert_eq!(found, wanted);
    }

    #[test]
    fn what_lies_elsewhere_is_known_before_the_data_go() {
        let (data, moved) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let profile = moved.path().join(ProfileId::new().to_string());
        std::fs::create_dir(&profile).unwrap();
        std::fs::create_dir(moved.path().join("Photos")).unwrap();
        let mut settings = FileSettings::default();
        settings.paths.profiles_dir = moved.path().display().to_string();
        save_file_settings(&data.path().join("settings.toml"), &settings).unwrap();
        assert_eq!(places(data.path()), [profile, data.path().to_path_buf()]);
    }

    #[test]
    fn only_a_few_places_are_told() {
        let places = ["a", "b", "c", "d"].map(PathBuf::from);
        assert_eq!(told(&places[..2]), "a\nb");
        assert_eq!(told(&places), "a\nb\nc\n\u{2026}");
    }

    #[test]
    fn the_uninstaller_does_not_wait_for_itself() {
        let one = |pid, name: &str| Identity {
            pid,
            created: 0,
            program: Path::new("HiddenPool").join(name),
        };
        assert!(!is_at_work_there(&one(1, "hiddenpool.exe"), 1));
        assert!(!is_at_work_there(&one(2, UNINSTALLER), 1));
        assert!(is_at_work_there(&one(2, "hiddenpool.exe"), 1));
    }
}
