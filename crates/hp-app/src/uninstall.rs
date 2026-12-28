//! What the installer asks the program about (08 §6.3, §6.4): whether it runs, and to take its
//! traces away before it goes. On a Mac there is no installer: the program does it itself.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context as _;
use hp_domain::ProfileId;
use hp_domain::backup::CopyKind;
use hp_domain::profile::EngineId;
use hp_platform::files::remove_folder;
use hp_platform::instance::InstanceLock;
use hp_platform::keychain::SystemKeychain;
use hp_platform::paths::{AppMode, DataRoots, canonical_root};
use hp_platform::process::{Identity, running_from};

use crate::args::Args;
use crate::output::{err, out};
use crate::paths::{instance_of, is_usual_root, resolve_existing_root};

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
    status_of(resolve_existing_root(args)?.as_slice())
}

/// Whether nobody uses any of these folders with data.
fn status_of(data: &[PathBuf]) -> anyhow::Result<ExitCode> {
    for data in data {
        if InstanceLock::try_acquire(data)?.is_none() {
            return Ok(ExitCode::from(RUNS));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The folders with data of the `program` in this folder: the one it finds by itself, and those the
/// person has chosen when they started it.
pub fn data_folders(args: &Args, program: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut folders = Vec::from_iter(resolve_existing_root(args)?);
    for folder in hp_platform::installed::data_folders(program)? {
        // It may be gone, or on a disk that is not here now.
        if let Ok(folder) = canonical_root(&folder, false)
            && !folders.contains(&folder)
        {
            folders.push(folder);
        }
    }
    Ok(folders)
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
    let exe = std::env::current_exe()?;
    let program = exe.parent().context("the program is in no folder")?;
    let folders = data_folders(args, program)?;
    let status = status_of(&folders)?;
    if status != ExitCode::SUCCESS {
        return Ok(status);
    }
    // A Mac lets such files go.
    if cfg!(windows) && is_at_work(program) {
        return Ok(ExitCode::from(RUNS));
    }
    // It would start a program that is not there any more.
    if let Err(error) = hp_core::forget_autostart() {
        err(&format!("HiddenPool: {error}"));
    }
    #[cfg(target_os = "macos")]
    hp_platform::desktop::forget_notes();
    if !remove_data {
        return Ok(ExitCode::SUCCESS);
    }
    let mut left = Vec::new();
    for data in &folders {
        if let Err(error) = hp_store::forget_key(&SystemKeychain, &instance_of(data)?) {
            err(&format!("HiddenPool: {error}"));
        }
        left.extend(delete(data));
    }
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

/// Deletes the data, tells of what it cannot delete, and answers with that.
fn delete(data: &Path) -> Vec<PathBuf> {
    let (mut left, holders) = (places(data), holders(data));
    left.retain(|place| {
        let removed = remove(place);
        if let Err(error) = &removed {
            err(&format!("HiddenPool: {error}"));
            out(&place.display().to_string());
        }
        removed.is_err()
    });
    for (folder, _) in holders {
        // It stays when something else is in it.
        let _ = std::fs::remove_dir(folder);
    }
    left
}

/// What to delete. When the person has chosen the folder for the `data`, there may be something else
/// in it.
pub fn places(data: &Path) -> Vec<PathBuf> {
    let is_usual = is_usual_root(data).unwrap_or(false);
    places_of(&holders(data), is_usual.then_some(data))
}

/// `own`: a folder nobody else has anything in.
fn places_of(holders: &[Holder], own: Option<&Path>) -> Vec<PathBuf> {
    let ours = holders.iter().flat_map(ours);
    let elsewhere = ours.filter(|place| own.is_none_or(|own| !place.starts_with(own)));
    elsewhere.chain(own.map(Path::to_path_buf)).collect()
}

/// A folder with things of the program, and what it is called when nobody has chosen another one.
type Holder = (PathBuf, &'static str);

const PROFILES: &str = "profiles";
const TOOLS: &str = "tools";
/// These lie nowhere else but with the settings.
const BESIDE_SETTINGS: [&str; 8] = [
    "backups",
    "downloads",
    "extensions",
    "geo",
    "logs",
    "run",
    "tor",
    "updates",
];
const ROOT: &str = "";

fn holders(data: &Path) -> Vec<Holder> {
    let roots = DataRoots::new(data.to_path_buf(), AppMode::CustomDir);
    let mut holders = vec![(roots.profiles, PROFILES)];
    holders.extend([hp_core::ENGINES, TOOLS].map(|name| (roots.components.join(name), name)));
    holders.extend(BESIDE_SETTINGS.map(|name| (roots.data.join(name), name)));
    holders.push((roots.data, ROOT));
    holders
}

/// Whether the program calls something so. A person may have a folder of backups or downloads too.
fn is_ours(holder: &str, name: &str) -> bool {
    let is_id = |name: &str| name.parse::<ProfileId>().is_ok();
    match holder {
        PROFILES => name == ".purge" || is_id(name.split('.').next().unwrap_or_default()),
        hp_core::ENGINES | TOOLS => {
            let all = [
                EngineId::ALIASMODE,
                EngineId::CAMOUCAT,
                EngineId::TOR,
                EngineId::XRAY,
            ];
            all.iter().any(|engine| engine.as_str() == name)
        }
        "backups" => {
            let is_kind = |kind: CopyKind| kind.as_str() == name;
            name == "restore.json" || CopyKind::ALL.into_iter().any(is_kind)
        }
        "downloads" => Path::new(name).extension() == Some(OsStr::new("part")),
        "extensions" | "tor" => is_id(name),
        "geo" => name.contains(".mmdb"),
        "logs" => name.starts_with("app.") || ["crash", "workers"].contains(&name),
        "run" => name.starts_with("state.json"),
        "updates" => name.starts_with(|c: char| c.is_ascii_digit()),
        ROOT => {
            let is_file = |file| name.starts_with(file);
            ["hiddenpool.db", "instance.lock", "settings.toml"]
                .into_iter()
                .any(is_file)
        }
        _ => false,
    }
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

fn ours((folder, holder): &Holder) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter(|entry| {
            let name = entry.file_name();
            name.to_str().is_some_and(|name| is_ours(holder, name))
        })
        .map(|entry| entry.path())
        .collect()
}

fn remove(place: &Path) -> io::Result<()> {
    if place.is_dir() {
        return remove_folder(place);
    }
    match std::fs::remove_file(place) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_ours_is_taken_out_of_a_folder_of_the_person() {
        let folder = tempfile::tempdir().unwrap();
        let (id, engines) = (ProfileId::new(), hp_core::ENGINES);
        let own = [
            "profiles/.purge/x".to_owned(),
            format!("profiles/{id}/Default"),
            format!("profiles/{id}.sealed/1.hpa"),
            format!("{engines}/aliasmode/159"),
            "tools/tor/15".to_owned(),
            "logs/crash/x".to_owned(),
            "logs/app.2026-12-27.log".to_owned(),
            "backups/daily/x.db".to_owned(),
            "downloads/tor-15.zip.part".to_owned(),
            "run/state.json".to_owned(),
            "hiddenpool.db".to_owned(),
            "hiddenpool.db-wal".to_owned(),
        ];
        let others = ["Photos/1.jpg", "downloads/film", "tools/drill"];
        for name in own.iter().map(String::as_str).chain(others) {
            let file = folder.path().join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        assert_eq!(delete(folder.path()), [] as [PathBuf; 0]);
        let mut left = Vec::new();
        let mut folders = vec![folder.path().to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    left.push(path);
                }
            }
        }
        left.sort();
        let mut others = others.map(|name| folder.path().join(name));
        others.sort();
        assert_eq!(left, others);
        for name in ["profiles", engines, "logs", "backups", "run"] {
            assert!(!folder.path().join(name).exists(), "{name}");
        }
    }

    /// The program has never followed these words of the settings, so neither may this.
    #[test]
    fn the_profiles_go_whatever_the_settings_say_of_their_place() {
        let (data, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let id = ProfileId::new().to_string();
        let ours = data.path().join("profiles").join(&id);
        for profile in [&ours, &other.path().join(&id)] {
            std::fs::create_dir_all(profile).unwrap();
        }
        let file = data.path().join("settings.toml");
        let moved = format!("[paths]\nprofiles_dir = {:?}\n", other.path());
        std::fs::write(&file, moved).unwrap();
        let holders = holders(data.path());
        assert_eq!(places_of(&holders, None), [ours, file]);
        // Where nobody else has anything, all of it goes.
        assert_eq!(places_of(&holders, Some(data.path())), [data.path()]);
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
