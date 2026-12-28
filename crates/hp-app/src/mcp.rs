//! `hiddenpool mcp`: the helper that programs with agents start to reach the running
//! application (06 §3.4). Its output belongs to the protocol; whatever people should know goes
//! to the error stream, which those programs show or write down.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use hp_core::load_file_settings;
use hp_domain::SystemClock;
use hp_domain::settings::Language;
use hp_mcp::{BridgeError, bridge};
use hp_platform::pipe::PipeClient;

use crate::args::Args;
use crate::locale::Locale;
use crate::output::err;
use crate::paths::{control_pipe_name, data_arguments, mcp_pipe_name, resolve_existing_root};

/// Arguments are seen by every program of the computer, the environment is not.
pub const KEY_ENV: &str = "HIDDENPOOL_MCP_KEY";
const STARTS_IN: Duration = Duration::from_secs(30);
/// A program that runs lets agents in by then, if it does at all.
const OPENS_IN: Duration = Duration::from_secs(5);
const LOOK_EVERY: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    NoKey = 2,
    /// The person has switched agents off.
    Closed = 3,
    UnknownKey = 4,
    NotRunning = 5,
}

impl Failure {
    fn text(self) -> &'static str {
        match self {
            Self::NoKey => "mcp.no_key",
            Self::Closed => "mcp.closed",
            Self::UnknownKey => "mcp.unknown_key",
            Self::NotRunning => "mcp.not_running",
        }
    }
}

pub fn run(args: &Args) -> anyhow::Result<ExitCode> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let done = runtime.block_on(carry(args));
    // A thread may still wait for the input, and nobody will give any.
    runtime.shutdown_background();
    Ok(match done? {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            err(&Locale::wanted(Language::System).text(failure.text()));
            ExitCode::from(failure as u8)
        }
    })
}

async fn carry(args: &Args) -> anyhow::Result<Result<(), Failure>> {
    let Some(key) = std::env::var(KEY_ENV).ok().filter(|key| !key.is_empty()) else {
        return Ok(Err(Failure::NoKey));
    };
    // Without data the program has never run, or they lie in another place now.
    let Some(root) = resolve_existing_root(args)? else {
        return Ok(Err(Failure::NotRunning));
    };
    let (pipe, control) = (mcp_pipe_name(&root)?, control_pipe_name(&root)?);
    let (mut input, mut output) = (tokio::io::stdin(), tokio::io::stdout());
    if PipeClient::connect(&control, Duration::ZERO).await.is_err() {
        let settings = load_file_settings(&root.join("settings.toml"), &SystemClock).settings;
        if !settings.mcp.start_app_for_stdio {
            return Ok(Err(Failure::NotRunning));
        }
        start_the_program(args)?;
    }
    // Whether the program runs, and since when that is so.
    let (mut was_up, mut since) = (false, Instant::now());
    loop {
        match bridge(&pipe, &key, &mut input, &mut output).await {
            Ok(()) => return Ok(Ok(())),
            Err(BridgeError::UnknownKey) => return Ok(Err(Failure::UnknownKey)),
            Err(BridgeError::Closed) => {
                let is_up = PipeClient::connect(&control, Duration::ZERO).await.is_ok();
                if is_up != was_up {
                    (was_up, since) = (is_up, Instant::now());
                }
                let (patience, failure) = if is_up {
                    (OPENS_IN, Failure::Closed)
                } else {
                    (STARTS_IN, Failure::NotRunning)
                };
                if since.elapsed() > patience {
                    return Ok(Err(failure));
                }
                tokio::time::sleep(LOOK_EVERY).await;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// Next to the clock, so that the person can go on with whatever they are doing.
fn start_the_program(args: &Args) -> anyhow::Result<()> {
    let program = std::env::current_exe()?.with_file_name(crate::PROGRAM);
    let mut arguments = vec!["--background".into()];
    arguments.extend(data_arguments(args)?);
    hp_platform::desktop::launch(&program, &arguments)?;
    Ok(())
}
