//! What the installer asks the program about (08 §6.3, §6.4): whether it runs, and to take its
//! traces away before it goes. On a Mac there is no installer: the program does it itself.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::Context as _;
use hp_domain::backup::CopyKind;
use hp_domain::profile::EngineId;
use hp_domain::{ProfileId, SystemClock};
use hp_platform::files::remove;
use hp_platform::instance::InstanceLock;
use hp_platform::keychain::SystemKeychain;
use hp_platform::paths::{AppMode, DataRoots, WRITE_TEST, canonical_root};
use hp_platform::process::{Identity, running_from};
use hp_store::{Store, StoreError};

use crate::args::Args;
use crate::connect::{Places, Program};
use crate::output::{err, out};
use crate::paths::{instance_of, is_usual_root, resolve_existing_root};
use crate::{crash, logging};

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
    let exe = std::env::current_exe()?;
    status_of(&data_folders(args, folder_of(&exe)?)?)
}

fn folder_of(exe: &Path) -> anyhow::Result<&Path> {
    exe.parent().context("the program is in no folder")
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

/// The folders with data of the `program` in this folder: the one it finds by itself, and those it
/// has worked with, which the person may have chosen when they started it.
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
    let program = folder_of(&exe)?;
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
    let settings = Places::of_this_person();
    let mut left = Vec::new();
    for data in &folders {
        if let Some(settings) = &settings
            && let Err(error) = leave_programs(data, settings)
        {
            err(&format!("HiddenPool: {error}"));
        }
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

/// Programs with agents would look for one that is gone, with keys that open nothing any more. The
/// entry of another copy stays: it has other data, and other agents.
fn leave_programs(data: &Path, places: &Places) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let agents = runtime.block_on(async {
        let store = Store::open(data, Arc::new(SystemClock)).await?;
        let agents = store.agents().list().await?;
        store.close().await?;
        Ok::<_, StoreError>(agents)
    })?;
    let hints: Vec<_> = agents.iter().map(|agent| agent.hint.clone()).collect();
    for agent in agents {
        let program = Program::of(agent.name.as_str());
        for file in program.disconnect(places, &agent.hint, &hints) {
            err(&format!("HiddenPool stays in {}", file.display()));
        }
    }
    Ok(())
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
const BACKUPS: &str = "backups";
/// The copies of one kind.
const COPIES: &str = "copies";
/// The versions of one browser or program.
const VERSIONS: &str = "versions";
const LOGS: &str = "logs";
/// These are among the logs.
const REPORTS: &str = "crash";
const OF_WORKERS: &str = "workers";
/// These lie nowhere else but with the settings.
const BESIDE_SETTINGS: [&str; 8] = [
    BACKUPS,
    "downloads",
    "extensions",
    "geo",
    LOGS,
    "run",
    "tor",
    "updates",
];
const ROOT: &str = "";

fn holders(data: &Path) -> Vec<Holder> {
    let roots = DataRoots::new(data.to_path_buf(), AppMode::CustomDir);
    let mut holders = vec![
        (roots.crash_reports(), REPORTS),
        (roots.worker_logs(), OF_WORKERS),
        (roots.profiles, PROFILES),
    ];
    for name in [hp_core::ENGINES, TOOLS] {
        let folder = roots.components.join(name);
        let engines = EngineId::ALL.iter().map(EngineId::as_str);
        holders.extend(engines.map(|engine| (folder.join(engine), VERSIONS)));
        holders.push((folder, name));
    }
    holders.push((roots.components.join(hp_core::OPEN), hp_core::OPEN));
    let backups = roots.data.join(BACKUPS);
    holders.extend(CopyKind::ALL.map(|kind| (backups.join(kind.as_str()), COPIES)));
    holders.extend(BESIDE_SETTINGS.map(|name| (roots.data.join(name), name)));
    holders.push((roots.data, ROOT));
    holders
}

/// The folders nobody else has anything in: the one with the `data`, or else those of the program in
/// it. Some may not be there yet.
pub fn own_folders(data: &Path) -> Vec<PathBuf> {
    /// The systems leave these wherever somebody has looked.
    const OF_THE_SYSTEM: [&str; 2] = [".DS_Store", "desktop.ini"];
    let holders = holders(data);
    let is_only_ours = |(folder, holder): &&Holder| {
        let is_known = |place: &Path| {
            is_ours(holder, place)
                || holders.iter().any(|(folder, _)| folder == place)
                || OF_THE_SYSTEM.iter().any(|name| place.ends_with(name))
        };
        let mut entries = std::fs::read_dir(folder).into_iter().flatten();
        entries.all(|entry| entry.is_ok_and(|entry| is_known(&entry.path())))
    };
    let own = holders.iter().filter(is_only_ours);
    let own = own.map(|(folder, _)| folder);
    if own.clone().any(|folder| folder == data) {
        return vec![data.to_path_buf()];
    }
    let inside = own.filter(|folder| folder.parent() == Some(data));
    inside.cloned().collect()
}

/// Whether something in the folder of a holder is of the program. A person may have a folder of
/// backups or downloads too.
fn is_ours(holder: &str, place: &Path) -> bool {
    let Some(name) = place.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    let is_id = |name: &str| name.parse::<ProfileId>().is_ok();
    match holder {
        PROFILES => name == ".purge" || is_id(name.split('.').next().unwrap_or_default()),
        hp_core::OPEN => hp_core::is_browser_copy(name),
        VERSIONS => hp_core::is_installation(place),
        BACKUPS => name == "restore.json",
        COPIES => hp_store::is_copy(name),
        "downloads" => hp_core::is_download(name),
        "extensions" | "tor" => is_id(name),
        "geo" => hp_core::is_geo_file(name),
        LOGS => logging::is_ours(name),
        REPORTS => crash::is_ours(name),
        OF_WORKERS => logging::is_of_worker(name),
        "run" => name.starts_with("state.json"),
        "updates" => hp_core::is_version(name),
        ROOT => {
            let files = [
                "hiddenpool.db",
                "instance.lock",
                "settings.toml",
                WRITE_TEST,
            ];
            files.iter().any(|file| name.starts_with(file))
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
    let places = entries.map(|entry| entry.path());
    places.filter(|place| is_ours(holder, place)).collect()
}

#[cfg(test)]
mod tests {
    use hp_domain::agent::Rights;
    use hp_domain::profile::AgentName;
    use hp_store::KeyMark;

    use super::*;
    use crate::connect::Way;

    #[test]
    fn programs_with_agents_forget_the_copy_that_goes_and_no_other() {
        let (data, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let places = Places::inside(home.path());
        let programs = [
            (Program::Cursor, ".cursor", "mcp.json", "hpmcp_ours-aB3d"),
            (Program::Codex, ".codex", "config.toml", "hpmcp_theirs-zZ9x"),
        ];
        let settings = programs.map(|(program, folder, file, key)| {
            let folder = home.path().join(folder);
            std::fs::create_dir(&folder).unwrap();
            let way = Way {
                address: "http://127.0.0.1:47811/mcp".to_owned(),
                key: key.to_owned(),
                program: "hiddenpool".to_owned(),
                args: Vec::new(),
            };
            program.connect(&places, &way).unwrap();
            folder.join(file)
        });
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let store = Store::open(data.path(), Arc::new(SystemClock)).await;
            let store = store.unwrap();
            for (byte, name, hint) in [(1, "Cursor", "aB3d"), (2, "ChatGPT Codex", "cC4e")] {
                let key = KeyMark {
                    hash: [byte; 32],
                    hint: hint.to_owned(),
                };
                let name = AgentName::new(name).unwrap();
                let agents = store.agents();
                agents.create(name, Rights::default(), key).await.unwrap();
            }
            store.close().await.unwrap();
        });
        leave_programs(data.path(), &places).unwrap();
        let has_entry = settings.map(|file| {
            let text = std::fs::read_to_string(file).unwrap();
            text.contains("hiddenpool")
        });
        assert_eq!(has_entry, [false, true]);
    }

    #[test]
    fn only_what_is_ours_is_taken_out_of_a_folder_of_the_person() {
        let folder = tempfile::tempdir().unwrap();
        let (id, engines) = (ProfileId::new(), hp_core::ENGINES);
        let own = [
            "profiles/.purge/x".to_owned(),
            format!("profiles/{id}/Default"),
            format!("profiles/{id}.sealed/1.hpa"),
            format!("{engines}/aliasmode/159/install.json"),
            format!("{}/{id}/Shop.app", hp_core::OPEN),
            format!("{}/{id}.{id}/Shop.app", hp_core::OPEN),
            "tools/tor/.staging-15-a/tor.exe".to_owned(),
            "logs/crash/20261227T120000Z-7.txt".to_owned(),
            "logs/crash/announced".to_owned(),
            format!("logs/workers/{id}.2026-12-27.log"),
            "logs/app.2026-12-27.log".to_owned(),
            "backups/daily/hiddenpool-20261227-120000-s14.db".to_owned(),
            "backups/restore.json".to_owned(),
            "downloads/tor-15.zip.part".to_owned(),
            "run/state.json".to_owned(),
            "updates/0.2.2/hiddenpool.exe".to_owned(),
            "hiddenpool.db".to_owned(),
            "hiddenpool.db-wal".to_owned(),
            ".write-test-7".to_owned(),
        ];
        let others = [
            "Photos/1.jpg",
            "backups/pre-update/films.db",
            "downloads/film",
            "downloads/film.mkv.part",
            "geo/GeoLite2-City.mmdb",
            "logs/app.log",
            "logs/crash/dump.txt",
            "logs/workers/nginx.log",
            "tools/drill",
            "tools/tor/15/firefox.exe",
            "updates/2024/drivers",
        ];
        let make = |name: &str| {
            let file = folder.path().join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        };
        for name in &own {
            make(name);
        }
        assert_eq!(own_folders(folder.path()), [folder.path()]);
        for name in others {
            make(name);
        }
        let open = hp_core::OPEN;
        let own = [
            "profiles",
            engines,
            open,
            BACKUPS,
            "extensions",
            "run",
            "tor",
        ];
        let own = own.map(|name| folder.path().join(name));
        assert_eq!(own_folders(folder.path()), own);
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
        for name in ["profiles", engines, hp_core::OPEN, "backups/daily", "run"] {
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
