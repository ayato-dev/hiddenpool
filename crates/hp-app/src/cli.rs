//! `hiddenpool cli`: one command to the running application over the `-ctl` channel (01 §7.8).

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use hp_domain::command::engines::{EngineInstall, EngineList};
use hp_domain::command::{CommandName, OperationOutcome, Reply, Request as _};
use hp_domain::engine::{EngineState, EngineVersion};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::id::RequestId;
use hp_domain::settings::Language;
use hp_ipc::control::{BusDispatch, BusWait, Hello, LONGEST_FRAME};
use hp_ipc::{IpcError, RpcClient};
use hp_platform::PlatformError;
use hp_platform::pipe::PipeClient;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::args::CliArgs;
use crate::locale::Locale;
use crate::output::{err, out};
use crate::paths::control_pipe_name;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a command may take that goes online, and `--wait` waits for an operation.
const WAIT_TIMEOUT: Duration = Duration::from_secs(300);
const MARGIN: Duration = Duration::from_secs(5);
const LOOK_EVERY: Duration = Duration::from_secs(1);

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
    /// Somebody has stopped it, in the window for example.
    fn cancelled() -> Self {
        Self::Command(CommandError::new(ErrorCode::Cancelled, []))
    }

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
            Self::Command(error) => {
                let told = in_full(error, locale);
                if error.code == ErrorCode::ConfirmationRequired {
                    format!("{told}\n{}", locale.text("cli.needs_yes"))
                } else {
                    told
                }
            }
            Self::Call(cause) => cause.clone(),
        }
    }
}

/// The error of a command with its arguments, for people and scripts alike.
fn in_full(error: &CommandError, locale: Locale) -> String {
    let told = locale.explain(error);
    let told = format!("{}: {told} ({})", error.code, error.error_id);
    let args: Vec<String> = error
        .message
        .args
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    if args.is_empty() {
        told
    } else {
        format!("{told} [{}]", args.join(", "))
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
    let known = CommandName::parse(command);
    let is_about_a_browser = matches!(
        known,
        Some(CommandName::EngineInstall | CommandName::EngineCheck)
    );
    let is_slow = known.is_some_and(|name| name.meta().slow);
    let patience = if is_slow { WAIT_TIMEOUT } else { CALL_TIMEOUT };
    let dispatch = BusDispatch {
        name: command.clone(),
        params,
        request_id: RequestId::new(),
        yes: args.yes,
    };
    match send(&client, &dispatch, patience).await? {
        Reply::Done(_) if args.wait && is_about_a_browser => {
            print_json(&to_json(&until_installed(&client, dispatch.params).await?));
        }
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
                OperationOutcome::Cancelled => return Err(Failure::cancelled()),
            }
        }
        Reply::Started(started) => print_json(&to_json(&started)),
    }
    Ok(())
}

async fn send(
    client: &RpcClient<impl AsyncRead + AsyncWrite + Send + 'static>,
    dispatch: &BusDispatch,
    patience: Duration,
) -> Result<Reply, Failure> {
    let reply = client
        .call(hp_ipc::control::BUS_DISPATCH, to_json(dispatch), patience)
        .await?;
    serde_json::from_value(reply).map_err(Failure::BadAnswer)
}

/// The work with a version of a browser goes on after the answer. Waits for its end, however long a
/// download takes.
async fn until_installed(
    client: &RpcClient<impl AsyncRead + AsyncWrite + Send + 'static>,
    about: Value,
) -> Result<EngineVersion, Failure> {
    let EngineInstall { engine, version } =
        serde_json::from_value(about).map_err(Failure::BadJson)?;
    loop {
        let look = BusDispatch {
            name: EngineList::NAME.to_owned(),
            params: json!({}),
            request_id: RequestId::new(),
            yes: false,
        };
        let versions = match send(client, &look, CALL_TIMEOUT).await? {
            Reply::Done(versions) => versions,
            Reply::Started(started) => to_json(&started),
        };
        let versions: Vec<EngineVersion> =
            serde_json::from_value(versions).map_err(Failure::BadAnswer)?;
        let mut versions = versions.into_iter();
        let known = versions.find(|known| known.engine == engine && known.version == version);
        let known = known.ok_or_else(Failure::cancelled)?;
        match known.state {
            state if state.is_busy() => tokio::time::sleep(LOOK_EVERY).await,
            EngineState::Installed => return Ok(known),
            EngineState::Failed(problem) => {
                let problem = to_json(&problem);
                let problem = problem["problem"].as_str().unwrap_or_default();
                let args = [("version", version.as_str()), ("problem", problem)];
                let error = CommandError::new(ErrorCode::EngineNotInstalled, args);
                return Err(Failure::Command(error));
            }
            _ => return Err(Failure::cancelled()),
        }
    }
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
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use hp_ipc::server::{HELLO, Service, serve};
    use hp_ipc::{RpcError, RpcRequest};
    use tokio_util::task::TaskTracker;

    use super::*;

    /// A program that brings a browser. With every look it is one state further.
    struct Brings(Vec<Value>, AtomicUsize);

    impl Service for Brings {
        const LONGEST_FRAME: usize = LONGEST_FRAME;

        fn hello(&self, _: Value) -> Result<Value, RpcError> {
            Ok(json!({}))
        }

        fn handle(&self, request: RpcRequest) -> impl Future<Output = Result<Value, RpcError>> {
            assert_eq!(request.params["name"], "engine_list");
            let look = self.1.fetch_add(1, Ordering::Relaxed);
            let version = |version: &str, state: &Value| {
                let mut told = json!({
                    "engine": "aliasmode", "name": "AliasMode", "based_on": "Chromium",
                    "version": version, "browser_version": version, "recommended": true,
                    "source_url": "", "license": "MIT", "download_size": 9, "installed_size": 9,
                    "profiles": 0,
                });
                let members = told.as_object_mut().unwrap();
                members.extend(state.as_object().unwrap().clone());
                told
            };
            let others = version("158.0", &json!({ "state": "installed" }));
            let versions = [others, version("159.0", &self.0[look])];
            std::future::ready(Ok(json!({ "Done": versions })))
        }
    }

    async fn ends_with(states: &[Value]) -> Result<EngineVersion, Failure> {
        let (ours, theirs) = tokio::io::duplex(1 << 16);
        let program = Arc::new(Brings(states.to_vec(), AtomicUsize::new(0)));
        tokio::spawn(serve(theirs, Arc::clone(&program), TaskTracker::new()));
        let client = RpcClient::new(ours, LONGEST_FRAME);
        client.call(HELLO, json!({}), CALL_TIMEOUT).await.unwrap();
        let about = json!({ "engine": "aliasmode", "version": "159.0" });
        let ended = until_installed(&client, about).await;
        assert_eq!(program.1.load(Ordering::Relaxed), states.len());
        ended
    }

    #[tokio::test(start_paused = true)]
    async fn whoever_waits_for_a_browser_hears_when_it_is_there() {
        let loads = json!({ "state": "downloading", "done": 1 });
        let unpacks = json!({ "state": "unpacking", "done": 1 });
        let installed = json!({ "state": "installed" });
        let ended = ends_with(&[loads.clone(), unpacks, installed]).await;
        assert_eq!(ended.unwrap().state, EngineState::Installed);

        let failed = json!({ "state": "failed", "problem": "network" });
        let failed = ends_with(&[loads.clone(), failed]).await.unwrap_err();
        assert_eq!(failed.exit(), Exit::CommandFailed);
        let told = failed.explain(Locale::En);
        assert!(told.contains("problem=network"), "{told}");

        let paused = json!({ "state": "paused", "done": 1 });
        let stopped = ends_with(&[loads, paused]).await.unwrap_err();
        assert!(matches!(stopped, Failure::Command(error) if error.code == ErrorCode::Cancelled));
    }

    #[test]
    fn missing_yes_has_its_own_exit_code_and_a_hint() {
        let failure = Failure::Command(CommandError::new(ErrorCode::ConfirmationRequired, []));
        assert_eq!(failure.exit(), Exit::NeedsConfirmation);
        assert!(failure.explain(Locale::Ru).contains("--yes"));
    }

    #[test]
    fn an_error_is_told_in_words() {
        for (reason, words) in [
            ("transfer_wrong_password", "Wrong password."),
            // Only for whoever reads the arguments.
            ("unknown or expired operation", "Invalid value."),
        ] {
            let error = CommandError::new(ErrorCode::ValidationError, [("reason", reason)]);
            let id = error.error_id.clone();
            let told = Failure::Command(error).explain(Locale::En);
            let wanted = format!("VALIDATION_ERROR: {words} ({id}) [reason={reason}]");
            assert_eq!(told, wanted);
        }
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
