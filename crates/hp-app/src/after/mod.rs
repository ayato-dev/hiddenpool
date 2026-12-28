//! What comes after the program has ended (08 §7.5): it starts again, a newer one takes its
//! place, or it leaves the computer.

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod place;
#[cfg(windows)]
#[path = "windows.rs"]
mod place;

use std::ffi::OsString;
use std::io;
use std::path::Path;
#[cfg(target_os = "macos")]
use std::process::ExitCode;

use anyhow::Context as _;
use hp_core::{AfterQuit, NewVersion};
use hp_platform::instance::InstanceLock;

#[cfg(not(target_os = "macos"))]
pub use self::place::NEW;
pub use self::place::tidy;
use crate::args::Args;
use crate::paths::{data_arguments, folder_for_others, resolve_root};
#[cfg(target_os = "macos")]
use crate::uninstall;

/// The lock of the data is free already: whoever starts now is the first.
pub fn follow(after: AfterQuit, args: &Args) -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    match after {
        AfterQuit::Restart => start(&exe, args),
        AfterQuit::Update {
            version: NewVersion::Installer(installer),
            starts,
        } => {
            // Without questions.
            let mut silently: Vec<OsString> = vec!["/S".into()];
            if starts {
                // It starts the program when it is done.
                silently.push("/R".into());
                if let Some(folder) = folder_for_others(args)? {
                    silently.extend(["/DATA".into(), folder.into()]);
                }
            }
            let begun = hp_platform::desktop::launch(&installer, &silently);
            if begun.is_err() && starts {
                // Nobody else would do it.
                start(&exe, args)?;
            }
            begun.context("the installer does not start")
        }
        AfterQuit::Update {
            version: NewVersion::Files(folder),
            starts,
        } => {
            let data = resolve_root(args).map_err(anyhow::Error::from);
            let replaced = data.and_then(|(data, _)| Ok(place::replace(&folder, &exe, &data)?));
            if starts {
                // Whatever has come of it, the person gets a program back.
                start(&exe, args)?;
            }
            replaced.context("the new version is not in place")
        }
        #[cfg(target_os = "macos")]
        AfterQuit::Remove { with_data } => {
            let cleaned = uninstall::clean_up(args, with_data)?;
            anyhow::ensure!(cleaned == ExitCode::SUCCESS, "not all folders are deleted");
            let bundle = hp_platform::desktop::bundle_of(&exe);
            let bundle = bundle.context("the program is not an application")?;
            hp_platform::desktop::to_trash(&bundle).context("the program is not in the bin")
        }
    }
}

/// While the files of a newer version came, anybody could open the program, and it needs those it has
/// begun with. Nobody can as long as the answer lives.
fn alone(data: &Path) -> io::Result<InstanceLock> {
    let lock = InstanceLock::try_acquire(data).map_err(io::Error::other)?;
    lock.ok_or_else(|| io::Error::other("the program runs again"))
}

fn start(exe: &Path, args: &Args) -> anyhow::Result<()> {
    let arguments = data_arguments(args)?;
    hp_platform::desktop::launch(exe, &arguments).context("the program does not start again")
}
