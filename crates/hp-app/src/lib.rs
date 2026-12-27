//! The HiddenPool application: command line, start order, window and tray.

mod after;
mod app;
mod args;
mod cli;
mod connect;
mod crash;
mod locale;
mod logging;
mod mcp;
mod net_worker;
mod output;
mod paths;
#[cfg(feature = "test-support")]
pub mod shots;
mod start_error;
pub mod ui;
mod uninstall;

#[cfg(windows)]
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context as _;
use clap::Parser as _;

use crate::args::{Args, CliArgs, Command};
#[cfg(windows)]
use crate::ui::setup::{DataFolders, Work};

rust_i18n::i18n!("locales", fallback = "en");

/// The file of the window program; the one for terminals is beside it.
#[cfg(windows)]
const PROGRAM: &str = "hiddenpool.exe";
#[cfg(target_os = "macos")]
const PROGRAM: &str = "hiddenpool";

/// The window program.
pub fn run() -> ExitCode {
    with_args(|args| match &args.command {
        Some(Command::Cli(cli_args)) => run_cli(args, cli_args),
        Some(Command::Mcp) => mcp::run(args),
        Some(Command::NetWorker { .. }) => Ok(net_worker::run()),
        Some(Command::InstanceStatus) => uninstall::status(args),
        Some(Command::UninstallCleanup { remove_data }) => uninstall::clean_up(args, *remove_data),
        #[cfg(windows)]
        Some(Command::SetupWindow {
            installer,
            folder,
            size,
        }) => {
            let work = Work::Install {
                installer: installer.clone(),
                folder: folder.clone(),
                size: size.map(|size| size * 1024),
            };
            show_setup(
                args,
                work,
                paths::resolve_existing_root(args)?.into_iter().collect(),
            )
        }
        #[cfg(windows)]
        Some(Command::RemovalWindow { folder }) => {
            let folder = folder.clone();
            show_setup(
                args,
                Work::Remove { folder },
                uninstall::data_folders(args)?,
            )
        }
        _ => Ok(app::run(args)),
    })
}

/// The program for terminals. A window program cannot write to the terminal it was started
/// from: `hiddenpool cli … > file` would leave the file empty (spike G23). This one answers
/// `cli` and `mcp` itself and hands everything else to the window program next to it.
pub fn run_in_console() -> ExitCode {
    with_args(|args| {
        match &args.command {
            Some(Command::Cli(cli_args)) => return run_cli(args, cli_args),
            Some(Command::Mcp) => return mcp::run(args),
            _ => {}
        }
        let program = std::env::current_exe()?.with_file_name(PROGRAM);
        let arguments: Vec<_> = std::env::args_os().skip(1).collect();
        hp_platform::desktop::launch(&program, &arguments)
            .with_context(|| format!("cannot start {}", program.display()))?;
        Ok(ExitCode::SUCCESS)
    })
}

/// `present`: the folders with data the work is about.
#[cfg(windows)]
fn show_setup(args: &Args, work: Work, present: Vec<PathBuf>) -> anyhow::Result<ExitCode> {
    let (usual, _) = paths::chosen_root(args)?;
    let data = DataFolders { usual, present };
    Ok(ui::setup::run(work, data, app::is_headless()))
}

fn run_cli(args: &Args, cli_args: &CliArgs) -> anyhow::Result<ExitCode> {
    let data = paths::resolve_existing_root(args)?;
    cli::run(data.as_deref(), cli_args)
}

/// Parses the arguments of the process and reports what `program` could not do.
fn with_args(program: impl FnOnce(&Args) -> anyhow::Result<ExitCode>) -> ExitCode {
    let args = match Args::try_parse() {
        Ok(args) => args,
        Err(e) => {
            // `--help` and `--version` also come here and are not failures.
            let code = e.exit_code();
            let _ = e.print();
            return ExitCode::from(u8::try_from(code).unwrap_or(2));
        }
    };
    program(&args).unwrap_or_else(|e| {
        output::err(&format!("HiddenPool: {e:#}"));
        ExitCode::from(1)
    })
}
