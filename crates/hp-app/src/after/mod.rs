//! What comes after the program has ended (08 §7.5): it starts again, a newer one takes its
//! place, or it leaves the computer.

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod place;
#[cfg(windows)]
#[path = "windows.rs"]
mod place;

use std::ffi::OsString;
use std::path::Path;
#[cfg(target_os = "macos")]
use std::process::ExitCode;

use anyhow::Context as _;
use hp_core::AfterQuit;

pub use self::place::tidy;
use crate::args::Args;
#[cfg(target_os = "macos")]
use crate::uninstall;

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
            let begun = hp_platform::desktop::launch(&installer, &silently);
            if begun.is_err() {
                // Nobody else would do it.
                start(&exe, args)?;
            }
            begun.context("the installer does not start")
        }
        AfterQuit::Replace(folder) => {
            let replaced = place::replace(&folder, &exe);
            // Whatever has come of it, the person gets a program back.
            start(&exe, args)?;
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

fn start(exe: &Path, args: &Args) -> anyhow::Result<()> {
    let mut arguments: Vec<OsString> = Vec::new();
    if let Some(folder) = &args.data_dir {
        arguments.extend(["--data-dir".into(), folder.clone().into_os_string()]);
    }
    hp_platform::desktop::launch(exe, &arguments).context("the program does not start again")
}
