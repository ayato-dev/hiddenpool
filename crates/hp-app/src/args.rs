//! Command line (01 §9.1, step 1).

use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "hiddenpool", version, about = "HiddenPool")]
pub struct Args {
    /// Start next to the clock, without opening the window.
    #[arg(long)]
    pub background: bool,

    /// Keep all data in this folder instead of the default one.
    #[arg(long, global = true, value_name = "DIR")]
    pub data_dir: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Send one command to the running application.
    Cli(CliArgs),
    /// Connect a program with agents, such as Claude Code or Cursor, over its standard streams.
    /// The key of the agent is read from `HIDDENPOOL_MCP_KEY`.
    Mcp,
    /// Becomes the network of one route. The program starts it itself.
    #[command(hide = true)]
    NetWorker {
        /// Only for the list of processes.
        #[arg(long)]
        route: String,
    },
    /// Keeps the files of one folder in memory. The program starts it itself.
    #[cfg(windows)]
    #[command(hide = true)]
    Memfs {
        #[arg(long)]
        folder: PathBuf,
    },
    /// Tells the installer whether the program runs: 0 when it does not.
    #[command(hide = true)]
    InstanceStatus,
    /// Takes the traces of the program away before its files go.
    #[command(hide = true)]
    UninstallCleanup {
        /// The profiles, the settings and the browsers as well.
        #[arg(long)]
        remove_data: bool,
    },
    /// The window of the installer: it asks where to put the program and shows how it goes.
    #[cfg(windows)]
    #[command(hide = true)]
    SetupWindow {
        /// Does the work when it is started with `/S`.
        #[arg(long)]
        installer: PathBuf,
        #[arg(long)]
        folder: PathBuf,
        /// How much it is going to write there, in KB.
        #[arg(long)]
        size: Option<u64>,
    },
    /// The same for taking the program away.
    #[cfg(windows)]
    #[command(hide = true)]
    RemovalWindow {
        /// Where the program and its uninstaller are.
        #[arg(long)]
        folder: PathBuf,
    },
    /// Panics on purpose to check the crash report.
    #[cfg(debug_assertions)]
    #[command(hide = true)]
    DebugPanic,
}

#[derive(Debug, clap::Args)]
pub struct CliArgs {
    /// Command name, for example `settings_general_get`.
    #[arg(required_unless_present = "list", conflicts_with = "list")]
    pub name: Option<String>,

    /// Parameters of the command as a JSON object.
    #[arg(long, value_name = "JSON")]
    pub json: Option<String>,

    /// Wait for the end of what goes on after the answer: a download of a browser, a check of its
    /// files or the end of the program.
    #[arg(long)]
    pub wait: bool,

    /// Confirm a dangerous command.
    #[arg(long)]
    pub yes: bool,

    /// Print the names of the commands this caller may use.
    #[arg(long)]
    pub list: bool,
}
