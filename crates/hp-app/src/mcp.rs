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
use crate::paths::{control_pipe_name, mcp_pipe_name, resolve_existing_root};

/// Arguments are seen by every program of the computer, the environment is not.
pub const KEY_ENV: &str = "HIDDENPOOL_MCP_KEY";
const STARTS_IN: Duration = Duration::from_secs(30);
const LOOK_EVERY: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    NoKey = 2,
    /// Nobody can come in: agents are switched off, or the program does not start.
    Closed = 3,
    UnknownKey = 4,
}

impl Failure {
    fn text(self) -> &'static str {
        match self {
            Self::NoKey => "mcp.no_key",
            Self::Closed => "mcp.closed",
            Self::UnknownKey => "mcp.unknown_key",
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
    // Without data nobody has been given a key either.
    let Some(root) = resolve_existing_root(args)? else {
        return Ok(Err(Failure::Closed));
    };
    let (pipe, control) = (mcp_pipe_name(&root)?, control_pipe_name(&root)?);
    let (mut input, mut output) = (tokio::io::stdin(), tokio::io::stdout());
    if PipeClient::connect(&control, Duration::ZERO).await.is_err() {
        let settings = load_file_settings(&root.join("settings.toml"), &SystemClock).settings;
        if !settings.mcp.start_app_for_stdio {
            return Ok(Err(Failure::Closed));
        }
        start_the_program(args)?;
    }
    let since = Instant::now();
    loop {
        match bridge(&pipe, &key, &mut input, &mut output).await {
            Ok(()) => return Ok(Ok(())),
            Err(BridgeError::UnknownKey) => return Ok(Err(Failure::UnknownKey)),
            // It may be opening the door right now.
            Err(BridgeError::Closed) if since.elapsed() < STARTS_IN => {
                let is_up = PipeClient::connect(&control, Duration::ZERO).await.is_ok();
                if is_up && since.elapsed() > STARTS_IN / 6 {
                    return Ok(Err(Failure::Closed));
                }
                tokio::time::sleep(LOOK_EVERY).await;
            }
            Err(BridgeError::Closed) => return Ok(Err(Failure::Closed)),
            Err(error) => return Err(error.into()),
        }
    }
}

/// Next to the clock, so that the person can go on with whatever they are doing.
fn start_the_program(args: &Args) -> anyhow::Result<()> {
    let program = std::env::current_exe()?.with_file_name("hiddenpool.exe");
    let mut arguments = vec!["--background".into()];
    if let Some(folder) = &args.data_dir {
        arguments.extend(["--data-dir".into(), folder.clone().into_os_string()]);
    }
    hp_platform::desktop::launch(&program, &arguments)?;
    Ok(())
}
