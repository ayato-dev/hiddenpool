//! What comes after the program has ended (08 §7.5): it starts again, or a newer one takes its
//! place.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use hp_core::AfterQuit;

use crate::args::Args;

/// Windows does not let anybody write over a program that runs, but it may get another name.
const OLD: &str = "old";

/// The lock of the data is free already: whoever starts now is the first.
pub fn follow(after: AfterQuit, args: &Args) -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    match after {
        AfterQuit::Restart => start(&exe, args),
        AfterQuit::Install(installer) => {
            // Without questions, and it starts the program when it is done.
            let mut silently: Vec<OsString> = vec!["/S".into(), "/R".into()];
            if let Some(folder) = &args.data_dir {
                silently.extend(["/DATA".into(), std::path::absolute(folder)?.into()]);
            }
            hp_platform::desktop::launch(&installer, &silently)
                .context("the installer does not start")
        }
        AfterQuit::Replace(folder) => {
            let place = exe.parent().context("the program has no folder")?;
            let replaced = replace(&folder, place);
            // Whatever has come of it, the person gets a program back.
            start(&exe, args)?;
            replaced.context("the new version is not in place")
        }
    }
}

fn start(exe: &Path, args: &Args) -> anyhow::Result<()> {
    let mut arguments: Vec<OsString> = Vec::new();
    if let Some(folder) = &args.data_dir {
        arguments.extend(["--data-dir".into(), folder.clone().into_os_string()]);
    }
    hp_platform::desktop::launch(exe, &arguments).context("the program does not start again")
}

/// Puts the files of `from` into `into`, all of them or none.
fn replace(from: &Path, into: &Path) -> io::Result<()> {
    let mut moved: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let done = (|| {
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let place = into.join(entry.file_name());
            let old = place.exists().then(|| old_name(&place));
            if let Some(old) = &old {
                if old.exists() {
                    fs::remove_file(old)?;
                }
                fs::rename(&place, old)?;
            }
            moved.push((place.clone(), old));
            fs::copy(entry.path(), place)?;
        }
        Ok(())
    })();
    if done.is_err() {
        for (place, old) in moved.into_iter().rev() {
            let _ = fs::remove_file(&place);
            if let Some(old) = old
                && let Err(error) = fs::rename(&old, &place)
            {
                tracing::error!(%error, "a file of the program does not come back");
            }
        }
    }
    done
}

fn old_name(place: &Path) -> PathBuf {
    let mut name = place.as_os_str().to_owned();
    name.push(".");
    name.push(OLD);
    name.into()
}

/// What a newer version has left of the one before. A helper of an agent may still be running
/// from there; then the next start does it.
pub fn tidy(folder: &Path) {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    for path in entries.map(|entry| entry.path()) {
        let is_ours = path.extension() == Some(OsStr::new(OLD))
            && path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("hiddenpool"));
        if is_ours {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(folder: &Path, name: &str) -> Option<String> {
        fs::read_to_string(folder.join(name)).ok()
    }

    #[test]
    fn a_new_version_takes_the_place_of_the_old_one() {
        let (new, own) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (folder, name, text) in [
            (&new, "hiddenpool.exe", "new"),
            (&new, "NOTICE", "new"),
            (&own, "hiddenpool.exe", "old"),
            (&own, "hiddenpool.exe.old", "older"),
            (&own, "portable.flag", ""),
        ] {
            fs::write(folder.path().join(name), text).unwrap();
        }
        fs::create_dir(own.path().join("data")).unwrap();
        replace(new.path(), own.path()).unwrap();
        assert_eq!(read(own.path(), "hiddenpool.exe").unwrap(), "new");
        assert_eq!(read(own.path(), "NOTICE").unwrap(), "new");
        assert_eq!(read(own.path(), "hiddenpool.exe.old").unwrap(), "old");
        assert!(own.path().join("portable.flag").exists() && own.path().join("data").exists());
        tidy(own.path());
        assert_eq!(read(own.path(), "hiddenpool.exe.old"), None);
        assert_eq!(read(own.path(), "hiddenpool.exe").unwrap(), "new");
    }

    #[test]
    fn when_a_file_is_held_the_old_version_stays_whole() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let (new, own) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for name in ["a.exe", "b.exe"] {
            fs::write(new.path().join(name), "new").unwrap();
            fs::write(own.path().join(name), "old").unwrap();
        }
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(own.path().join("b.exe"))
            .unwrap();
        assert!(replace(new.path(), own.path()).is_err());
        drop(held);
        assert_eq!(read(own.path(), "a.exe").unwrap(), "old");
        assert_eq!(read(own.path(), "b.exe").unwrap(), "old");
    }
}
