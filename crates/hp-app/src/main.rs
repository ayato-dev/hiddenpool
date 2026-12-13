//! `hiddenpool`: the application and its command line client.

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod args;
#[cfg(windows)]
mod cli;
#[cfg(windows)]
mod crash;
#[cfg(windows)]
mod logging;
#[cfg(windows)]
mod output;
#[cfg(windows)]
mod paths;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use clap::Parser;

    use crate::args::{Args, Command};

    let args = match Args::try_parse() {
        Ok(args) => args,
        Err(e) => {
            // `--help` and `--version` also come here and are not failures.
            let code = e.exit_code();
            let _ = e.print();
            return std::process::ExitCode::from(u8::try_from(code).unwrap_or(2));
        }
    };
    let result = match &args.command {
        Some(Command::Cli(cli_args)) => {
            paths::resolve_existing_root(&args).map(|root| match root {
                Some(data) => cli::run(&data, cli_args),
                None => cli::not_running(),
            })
        }
        _ => app::run(&args),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            output::err(&format!("HiddenPool: {e:#}"));
            std::process::ExitCode::from(1)
        }
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    use std::io::Write;

    let _ = writeln!(std::io::stderr(), "HiddenPool runs on Windows only.");
    std::process::ExitCode::FAILURE
}
