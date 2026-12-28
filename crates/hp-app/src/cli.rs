//! `hiddenpool cli`: one command to the running application over the `-ctl` channel (01 §7.8).

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use hp_domain::command::{CommandName, OperationOutcome, Reply};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::id::RequestId;
use hp_domain::settings::Language;
use hp_ipc::control::{BusDispatch, BusWait, Hello, LONGEST_FRAME};
use hp_ipc::{IpcError, RpcClient};
use hp_platform::PlatformError;
use hp_platform::pipe::PipeClient;
use serde_json::{Value, json};

use crate::args::CliArgs;
use crate::locale::Locale;
use crate::output::{err, out};
use crate::paths::control_pipe_name;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a command may take that goes online, and `--wait` waits for an operation.
const WAIT_TIMEOUT: Duration = Duration::from_secs(300);
const MARGIN: Duration = Duration::from_secs(5);

/// Exit codes of `hiddenpool cli` (01 §7.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exit {
    CommandFailed = 1,
    BadArguments = 2,
    NotRunning = 3,
    NeedsConfirmation = 4,
}

/// Why the command brought no answer.
#[derive(Debug)]
enum Failure {
    NotRunning,
    NoName,
    BadJson(serde_json::Error),
    BadAnswer(serde_json::Error),
    Connection(String),
    /// The core rejected the command.
    Command(CommandError),
    /// The channel rejected the call.
    Call(String),
}

impl From<IpcError> for Failure {
    fn from(error: IpcError) -> Self {
        match error {
            IpcError::Rpc(rpc) => rpc
                .as_command_error()
                .map_or_else(|| Self::Call(rpc.to_string()), Self::Command),
            other => Self::Connection(other.to_string()),
        }
    }
}

impl From<PlatformError> for Failure {
    fn from(error: PlatformError) -> Self {
        match error {
            PlatformError::PipeNotFound => Self::NotRunning,
            other => Self::Connection(other.to_string()),
        }
    }
}

impl Failure {
    /// Validation problems are bad arguments, the missing `--yes` has its own code.
    fn exit(&self) -> Exit {
        match self {
            Self::NotRunning => Exit::NotRunning,
            Self::NoName | Self::BadJson(_) => Exit::BadArguments,
            Self::Command(error) => match error.code {
                ErrorCode::ConfirmationRequired => Exit::NeedsConfirmation,
                ErrorCode::ValidationError => Exit::BadArguments,
                _ => Exit::CommandFailed,
            },
            Self::BadAnswer(_) | Self::Connection(_) | Self::Call(_) => Exit::CommandFailed,
        }
    }

    fn explain(&self, locale: Locale) -> String {
        match self {
            Self::NotRunning => locale.text("cli.not_running").into_owned(),
            Self::NoName => locale.text("cli.no_name").into_owned(),
            Self::BadJson(e) => locale.fill("cli.bad_json", &[("error", &e.to_string())]),
            Self::BadAnswer(e) => locale.fill("cli.bad_answer", &[("error", &e.to_string())]),
            Self::Connection(cause) => locale.fill("cli.connection", &[("error", cause)]),
            Self::Command(error) if error.code == ErrorCode::ConfirmationRequired => {
                format!("{}\n{}", in_full(error), locale.text("cli.needs_yes"))
            }
            Self::Command(error) => in_full(error),
            Self::Call(cause) => cause.clone(),
        }
    }
}

/// The error of a command with its arguments, for people and scripts alike.
fn in_full(error: &CommandError) -> String {
    let args: Vec<String> = error
        .message
        .args
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    if args.is_empty() {
        error.to_string()
    } else {
        format!("{error} [{}]", args.join(", "))
    }
}

/// `data_root` is `None` when the data folder does not exist: then there is nothing to talk to.
pub fn run(data_root: Option<&Path>, args: &CliArgs) -> anyhow::Result<ExitCode> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let done = match data_root {
        Some(data_root) => runtime.block_on(execute(data_root, args)),
        None => Err(Failure::NotRunning),
    };
    Ok(match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            // The settings belong to the running program; the client speaks like Windows.
            err(&failure.explain(Locale::wanted(Language::System)));
            ExitCode::from(failure.exit() as u8)
        }
    })
}

async fn execute(data_root: &Path, args: &CliArgs) -> Result<(), Failure> {
    let params = parse_params(args.json.as_deref())?;
    let name = control_pipe_name(data_root)?;
    let pipe = PipeClient::connect(&name, CONNECT_TIMEOUT).await?;
    let client = RpcClient::new(pipe, LONGEST_FRAME);
    client
        .call(
            hp_ipc::server::HELLO,
            to_json(&Hello::current(env!("CARGO_PKG_VERSION"))),
            CALL_TIMEOUT,
        )
        .await?;

    if args.list {
        let names = client
            .call(hp_ipc::control::BUS_LIST, json!({}), CALL_TIMEOUT)
            .await?;
        for name in names
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            out(name);
        }
        return Ok(());
    }
    let Some(command) = &args.name else {
        return Err(Failure::NoName);
    };
    let is_slow = CommandName::parse(command).is_some_and(|name| name.meta().slow);
    let patience = if is_slow { WAIT_TIMEOUT } else { CALL_TIMEOUT };
    let dispatch = BusDispatch {
        name: command.clone(),
        params,
        request_id: RequestId::new(),
        yes: args.yes,
    };
    let reply = client
        .call(hp_ipc::control::BUS_DISPATCH, to_json(&dispatch), patience)
        .await?;
    let reply = serde_json::from_value(reply).map_err(Failure::BadAnswer)?;
    match reply {
        Reply::Done(value) => print_json(&value),
        Reply::Started(started) if args.wait => {
            let wait = BusWait {
                op_id: started.op_id,
                timeout_ms: u64::try_from(WAIT_TIMEOUT.as_millis()).unwrap_or(u64::MAX),
            };
            let outcome = client
                .call(
                    hp_ipc::control::BUS_WAIT,
                    to_json(&wait),
                    WAIT_TIMEOUT + MARGIN,
                )
                .await?;
            match serde_json::from_value(outcome).map_err(Failure::BadAnswer)? {
                OperationOutcome::Succeeded(value) => print_json(&value),
                OperationOutcome::Failed(error) => return Err(Failure::Command(error)),
                OperationOutcome::Cancelled => {
                    let cancelled = CommandError::new(ErrorCode::Cancelled, []);
                    return Err(Failure::Command(cancelled));
                }
            }
        }
        Reply::Started(started) => print_json(&to_json(&started)),
    }
    Ok(())
}

fn parse_params(json: Option<&str>) -> Result<Value, Failure> {
    let Some(text) = json else {
        return Ok(json!({}));
    };
    serde_json::from_str(text).map_err(Failure::BadJson)
}

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn print_json(value: &Value) {
    out(&value.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_yes_has_its_own_exit_code_and_a_hint() {
        let failure = Failure::Command(CommandError::new(ErrorCode::ConfirmationRequired, []));
        assert_eq!(failure.exit(), Exit::NeedsConfirmation);
        assert!(failure.explain(Locale::Ru).contains("--yes"));
    }

    #[test]
    fn validation_is_bad_arguments_and_the_rest_is_a_failed_command() {
        let validation = Failure::Command(CommandError::new(
            ErrorCode::ValidationError,
            [("field", "command")],
        ));
        assert_eq!(validation.exit(), Exit::BadArguments);
        assert!(validation.explain(Locale::Ru).contains("field=command"));
        let busy = Failure::Command(CommandError::new(ErrorCode::Busy, []));
        assert_eq!(busy.exit(), Exit::CommandFailed);
    }

    #[test]
    fn bad_json_is_bad_arguments() {
        assert_eq!(
            parse_params(Some("{oops")).unwrap_err().exit(),
            Exit::BadArguments
        );
        assert_eq!(parse_params(None).unwrap(), json!({}));
    }
}
