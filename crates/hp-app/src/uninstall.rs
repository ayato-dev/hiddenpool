//! What the installer asks the program about (08 §6.3, §6.4): whether it runs, and to take its
//! traces away before it goes. On a Mac there is no installer: the program does it itself.

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use hp_core::load_file_settings;
use hp_domain::{ProfileId, SystemClock};
use hp_platform::instance::InstanceLock;
use hp_platform::keychain::SystemKeychain;

use crate::args::Args;
use crate::output::{err, out};
use crate::paths::{instance_of, resolve_existing_root};

/// Somebody works with the program, so its files must stay.
const RUNS: u8 = 3;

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

/// Before the files of the program go. Prints what it could not delete.
pub fn clean_up(args: &Args, remove_data: bool) -> anyhow::Result<ExitCode> {
    let status = status(args)?;
    if status != ExitCode::SUCCESS {
        return Ok(status);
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
    places.push(data);
    let mut is_clean = true;
    for place in places {
        if let Err(error) = remove(&place) {
            is_clean = false;
            err(&format!("HiddenPool: {error}"));
            out(&place.display().to_string());
        }
    }
    Ok(ExitCode::from(u8::from(!is_clean)))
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
}
