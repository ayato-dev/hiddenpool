//! `hiddenpool cli`: one command to the running application over the `-ctl` channel (01 §7.8).

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use hp_domain::command::{OperationOutcome, Reply};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::id::RequestId;
use hp_ipc::control::{BusDispatch, BusWait, Hello};
use hp_ipc::{IpcError, RpcClient};
use hp_platform::PlatformError;
use hp_platform::pipe::PipeClient;
use serde_json::{Value, json};

use crate::args::CliArgs;
use crate::output::{err, out};
use crate::paths::control_pipe_name;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// How long `--wait` waits for an operation.
const WAIT_TIMEOUT: Duration = Duration::from_secs(300);
const MARGIN: Duration = Duration::from_secs(5);

const NOT_RUNNING: &str = "HiddenPool не запущен. Запустите приложение и повторите";

/// Exit codes of `hiddenpool cli` (01 §7.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exit {
    CommandFailed = 1,
    BadArguments = 2,
    NotRunning = 3,
    NeedsConfirmation = 4,
}

#[derive(Debug)]
struct Failure {
    exit: Exit,
    text: String,
}

impl Failure {
    fn new(exit: Exit, text: impl Into<String>) -> Self {
        Self {
            exit,
            text: text.into(),
        }
    }

    fn transport(error: &IpcError) -> Self {
        Self::new(
            Exit::CommandFailed,
            format!("связь с HiddenPool прервана: {error}"),
        )
    }

    /// A rejected call: validation problems are bad arguments, the missing `--yes` has its own
    /// code, everything else is a failed command.
    fn command(error: &CommandError) -> Self {
        let args: Vec<String> = error
            .message
            .args
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        let mut text = format!("{error}");
        if !args.is_empty() {
            text.push_str(" [");
            text.push_str(&args.join(", "));
            text.push(']');
        }
        match error.code {
            ErrorCode::ConfirmationRequired => Self::new(
                Exit::NeedsConfirmation,
                format!("{text}\nДействие требует подтверждения. Повторите с --yes"),
            ),
            ErrorCode::ValidationError => Self::new(Exit::BadArguments, text),
            _ => Self::new(Exit::CommandFailed, text),
        }
    }

    fn from_call(error: &IpcError) -> Self {
        match error {
            IpcError::Rpc(rpc) => rpc.as_command_error().map_or_else(
                || Self::new(Exit::CommandFailed, rpc.to_string()),
                |e| Self::command(&e),
            ),
            other => Self::transport(other),
        }
    }
}

/// The data folder does not exist, so there is nothing to talk to.
pub fn not_running() -> ExitCode {
    err(NOT_RUNNING);
    ExitCode::from(Exit::NotRunning as u8)
}

pub fn run(data_root: &Path, args: &CliArgs) -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            err(&format!("не удалось запустить клиент: {e}"));
            return ExitCode::from(Exit::CommandFailed as u8);
        }
    };
    match runtime.block_on(execute(data_root, args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            err(&failure.text);
            ExitCode::from(failure.exit as u8)
        }
    }
}

async fn execute(data_root: &Path, args: &CliArgs) -> Result<(), Failure> {
    let params = parse_params(args.json.as_deref())?;
    let name = control_pipe_name(data_root)
        .map_err(|e| Failure::new(Exit::CommandFailed, e.to_string()))?;
    let pipe = match PipeClient::connect(&name, CONNECT_TIMEOUT).await {
        Ok(pipe) => pipe,
        Err(PlatformError::PipeNotFound) => {
            return Err(Failure::new(Exit::NotRunning, NOT_RUNNING));
        }
        Err(e) => return Err(Failure::new(Exit::CommandFailed, e.to_string())),
    };
    let client = RpcClient::new(pipe);
    client
        .call(
            hp_ipc::control::HELLO,
            to_json(&Hello::current(env!("CARGO_PKG_VERSION"))),
            CALL_TIMEOUT,
        )
        .await
        .map_err(|e| Failure::from_call(&e))?;

    if args.list {
        let names = client
            .call(hp_ipc::control::BUS_LIST, json!({}), CALL_TIMEOUT)
            .await
            .map_err(|e| Failure::from_call(&e))?;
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
        return Err(Failure::new(Exit::BadArguments, "не указано имя команды"));
    };
    let dispatch = BusDispatch {
        name: command.clone(),
        params,
        request_id: RequestId::new(),
        yes: args.yes,
    };
    let reply = client
        .call(
            hp_ipc::control::BUS_DISPATCH,
            to_json(&dispatch),
            CALL_TIMEOUT,
        )
        .await
        .map_err(|e| Failure::from_call(&e))?;
    let reply: Reply = serde_json::from_value(reply)
        .map_err(|e| Failure::new(Exit::CommandFailed, format!("непонятный ответ: {e}")))?;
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
                .await
                .map_err(|e| Failure::from_call(&e))?;
            match serde_json::from_value::<OperationOutcome>(outcome) {
                Ok(OperationOutcome::Succeeded(value)) => print_json(&value),
                Ok(OperationOutcome::Failed(error)) => return Err(Failure::command(&error)),
                Ok(OperationOutcome::Cancelled) => {
                    return Err(Failure::command(&CommandError::new(
                        ErrorCode::Cancelled,
                        [],
                    )));
                }
                Err(e) => {
                    return Err(Failure::new(
                        Exit::CommandFailed,
                        format!("непонятный ответ: {e}"),
                    ));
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
    serde_json::from_str(text)
        .map_err(|e| Failure::new(Exit::BadArguments, format!("--json: неверный JSON: {e}")))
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
        let failure = Failure::command(&CommandError::new(ErrorCode::ConfirmationRequired, []));
        assert_eq!(failure.exit, Exit::NeedsConfirmation);
        assert!(failure.text.contains("--yes"));
    }

    #[test]
    fn validation_is_bad_arguments_and_the_rest_is_a_failed_command() {
        let validation = Failure::command(&CommandError::new(
            ErrorCode::ValidationError,
            [("field", "command")],
        ));
        assert_eq!(validation.exit, Exit::BadArguments);
        assert!(validation.text.contains("field=command"));
        let busy = Failure::command(&CommandError::new(ErrorCode::Busy, []));
        assert_eq!(busy.exit, Exit::CommandFailed);
    }

    #[test]
    fn bad_json_is_bad_arguments() {
        assert_eq!(
            parse_params(Some("{oops")).unwrap_err().exit,
            Exit::BadArguments
        );
        assert_eq!(parse_params(None).unwrap(), json!({}));
    }
}
