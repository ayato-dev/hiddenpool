//! The application process: the start order of 01 §9.1 for the part that exists in M1.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use hp_core::{ControlServer, Core, CoreDeps, SettingsService, load_file_settings};
use hp_domain::command::system::AppQuit;
use hp_domain::command::{Caller, Command, CommandBus, Envelope};
use hp_domain::id::RequestId;
use hp_domain::settings::FileSettings;
use hp_domain::{Clock, SystemClock};
use hp_ipc::RpcClient;
use hp_ipc::control::{AppActivate, Hello};
use hp_platform::PlatformError;
use hp_platform::instance::InstanceLock;
use hp_platform::paths::{DataRoots, startup_checks};
use hp_platform::pipe::PipeClient;
use hp_store::{Store, StoreError};
use serde_json::json;

use crate::args::{Args, Command as Subcommand};
use crate::output::err;
use crate::paths::{control_pipe_name, resolve_root};
use crate::{crash, logging};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const LOG_ENV: &str = "HIDDENPOOL_LOG";
/// Tests and scripts set this to get the error on stderr only, without a modal window.
const NO_MSGBOX_ENV: &str = "HIDDENPOOL_NO_MSGBOX";
const SECOND_LAUNCH_TIMEOUT: Duration = Duration::from_secs(3);
const CONNECT_RETRY: Duration = Duration::from_millis(50);
/// Time for clients that are still talking to be answered when the application quits.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

const FIRST_INSTANCE_HUNG: &str = "HiddenPool уже запущен, но не отвечает. Завершите процесс hiddenpool.exe без аргументов в диспетчере задач и запустите снова.";

/// Exit code of the application when it cannot open its `-ctl` channel (01 §7.1).
const EXIT_CONTROL_CHANNEL: u8 = 11;

/// Reports a reason to stop where the user can see it: on stderr, and in a message box unless
/// the environment asks otherwise. The exit code is 1.
fn fatal(text: &str) -> ExitCode {
    fatal_with(text, 1)
}

fn fatal_with(text: &str, code: u8) -> ExitCode {
    err(text);
    if std::env::var_os(NO_MSGBOX_ENV).is_none() {
        hp_platform::msgbox::error("HiddenPool", text);
    }
    ExitCode::from(code)
}

/// A reason to stop after the runtime started: the text for the user and the exit code.
struct Stop {
    text: String,
    code: u8,
}

impl Stop {
    fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            code: 1,
        }
    }
}

/// What the user is told when the database cannot be opened (08 §2.12); the English cause
/// goes to the log.
fn database_problem(error: &StoreError, data: &Path, logs_dir: &Path) -> String {
    match error {
        StoreError::ForeignFile(path) => {
            format!("Файл {} не является базой HiddenPool.", path.display())
        }
        StoreError::NewerSchema { found, .. } => format!(
            "База создана более новой версией HiddenPool (схема {found}). Установите актуальную версию HiddenPool."
        ),
        StoreError::Corrupted(_) => format!(
            "База данных повреждена: {}. Подробности в журнале: {}",
            hp_store::database_path(data).display(),
            logs_dir.display()
        ),
        other => format!(
            "Не удалось открыть базу данных в папке {}: {other}\nПодробности в журнале: {}",
            data.display(),
            logs_dir.display()
        ),
    }
}

pub fn run(args: &Args) -> anyhow::Result<ExitCode> {
    let (data, mode) = resolve_root(args)?;
    // Step 1a: first of all, before keys and secrets exist in memory.
    let wer = hp_platform::wer::no_heap_in_reports();

    // Step 2.
    let roots = DataRoots::from(data.clone(), mode, &FileSettings::default());
    let exe = std::env::current_exe()?;
    let exe_dir = exe.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    if let Err(problem) = startup_checks(&roots, &exe_dir, &std::env::temp_dir()) {
        return Ok(fatal(&problem.to_string()));
    }
    let logs_dir = data.join("logs");
    let crash_dir = logs_dir.join("crash");
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    crash::install(crash_dir.clone(), VERSION, Arc::clone(&clock));
    #[cfg(debug_assertions)]
    if matches!(args.command, Some(Subcommand::DebugPanic)) {
        debug_panic();
    }

    // Step 3.
    let lock = match InstanceLock::try_acquire(&data) {
        Ok(Some(lock)) => lock,
        Ok(None) => return Ok(second_launch(&data)),
        Err(e) => {
            return Ok(fatal(&format!(
                "Не удалось взять блокировку в папке {}: {e}",
                data.display()
            )));
        }
    };
    crash::prune(&crash_dir, crash::KEPT_REPORTS);

    // Steps 4 and 5 run in the opposite order: the log level lives in settings.toml. The file
    // is read quietly first, and what it found is logged as soon as the log exists.
    let settings_path = data.join("settings.toml");
    let loaded = load_file_settings(&settings_path, clock.as_ref());
    let env_filter = std::env::var(LOG_ENV).ok();
    let log = logging::init(&logs_dir, loaded.settings.log.level, env_filter.as_deref());
    if let Err(e) = &log {
        err(&format!("Журнал в файл не пишется: {e}"));
    }
    tracing::info!(version = VERSION, step = "start", mode = ?mode, "HiddenPool starts");
    if let Err(e) = wer {
        tracing::warn!(error = %e, "crash reports may include the process heap");
    }
    if let Some(backup) = &loaded.damaged_backup {
        tracing::warn!(backup = %backup.display(), "settings.toml was damaged, defaults applied");
    }
    for correction in &loaded.corrections {
        tracing::warn!(key = %correction.key, value = %correction.value, "settings value corrected");
    }
    tracing::info!(step = "settings", "settings.toml read");

    // Step 6.
    // 01 §10.1: half of the logical cores, at least 2 and at most 8.
    let workers = std::thread::available_parallelism()
        .map_or(2, std::num::NonZero::get)
        .div_euclid(2)
        .clamp(2, 8);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .thread_name("hp-core")
        .enable_all()
        .build()?;
    tracing::info!(step = "runtime", "tokio runtime started");
    let result = runtime.block_on(serve(&data, &logs_dir, settings_path, loaded, clock));
    runtime.shutdown_timeout(Duration::from_secs(2));
    drop(lock);
    tracing::info!(step = "stopped", "HiddenPool stopped");
    Ok(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(stop) => fatal_with(&stop.text, stop.code),
    })
}

/// Steps 7 and 8, the control channel, and the wait for the end. An error says why to stop.
async fn serve(
    data: &Path,
    logs_dir: &Path,
    settings_path: PathBuf,
    loaded: hp_core::FileSettingsLoad,
    clock: Arc<dyn Clock>,
) -> Result<(), Stop> {
    // Step 7.
    let store = Store::open(data, Arc::clone(&clock)).await.map_err(|e| {
        tracing::error!(error = %e, "cannot open the database");
        Stop::new(database_problem(&e, data, logs_dir))
    })?;
    tracing::info!(step = "database", "database opened");

    // Step 8.
    let settings = SettingsService::open(&store, settings_path, loaded)
        .await
        .map_err(|e| Stop::new(format!("Не удалось прочитать настройки: {e}")))?;
    let core = Core::start(CoreDeps::new(store, clock, settings))
        .map_err(|e| Stop::new(format!("Не удалось запустить ядро: {e}")))?;
    tracing::info!(step = "core", "core started");

    let pipe = control_pipe_name(data).map_err(|e| Stop::new(e.to_string()))?;
    let control = ControlServer::spawn(
        core.clone(),
        &pipe,
        Box::new(|argv| {
            // The window arrives with the interface plan; the activation is only recorded.
            tracing::info!(
                arguments = argv.len(),
                "activation requested by a second launch"
            );
        }),
    )
    .map_err(|e| {
        tracing::error!(error = %e, "cannot open the control channel");
        Stop {
            text: format!(
                "Не удалось открыть канал управления: {e}. Имя канала занято другой программой или сеансом."
            ),
            code: EXIT_CONTROL_CHANNEL,
        }
    })?;
    tracing::info!(step = "control", "control channel is listening");

    tokio::select! {
        () = core.shutdown_signal().wait() => {}
        interrupted = tokio::signal::ctrl_c() => {
            if let Err(e) = interrupted {
                tracing::warn!(error = %e, "cannot listen for Ctrl+C");
            }
            tracing::info!("Ctrl+C received, quitting");
            quit(&core).await;
        }
    }
    control.shutdown(SHUTDOWN_GRACE).await;
    Ok(())
}

/// The same path as the `app_quit` command, so Ctrl+C closes the store properly.
async fn quit(core: &Core) {
    let envelope = Envelope {
        request_id: RequestId::new(),
        caller: Caller::System,
        command: Command::AppQuit(AppQuit {}),
        confirmed: true,
    };
    if let Err(e) = core.dispatch(envelope).await {
        tracing::error!(error = %e, "app_quit failed");
        core.shutdown_signal().trigger();
        return;
    }
    core.shutdown_signal().wait().await;
}

/// A second launch asks the first to show itself (01 §9.2).
fn second_launch(data: &Path) -> ExitCode {
    // Not `args()`: that panics on an argument that is not valid Unicode.
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => return fatal(&format!("Не удалось запустить HiddenPool: {e}")),
    };
    let attempt = runtime.block_on(async {
        tokio::time::timeout(SECOND_LAUNCH_TIMEOUT, activate_first(data, argv)).await
    });
    match attempt {
        Ok(Ok(())) => ExitCode::SUCCESS,
        // Either the channel stayed silent for the whole time or the first instance failed
        // the call: in both cases it is not serving.
        Ok(Err(_)) | Err(_) => fatal(FIRST_INSTANCE_HUNG),
    }
}

async fn activate_first(data: &Path, argv: Vec<String>) -> Result<(), String> {
    let name = control_pipe_name(data).map_err(|e| e.to_string())?;
    // The first instance takes the lock before it opens the channel, so the pipe may not be
    // there yet.
    let pipe = loop {
        match PipeClient::connect(&name, SECOND_LAUNCH_TIMEOUT).await {
            Ok(pipe) => break pipe,
            Err(PlatformError::PipeNotFound) => tokio::time::sleep(CONNECT_RETRY).await,
            Err(e) => return Err(e.to_string()),
        }
    };
    let client = RpcClient::new(pipe);
    client
        .call(
            hp_ipc::control::HELLO,
            json!(Hello::current(VERSION)),
            SECOND_LAUNCH_TIMEOUT,
        )
        .await
        .map_err(|e| e.to_string())?;
    client
        .call(
            hp_ipc::control::APP_ACTIVATE,
            json!(AppActivate { argv }),
            SECOND_LAUNCH_TIMEOUT,
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(debug_assertions)]
#[allow(
    clippy::panic,
    reason = "debug-only command that checks the crash report"
)]
fn debug_panic() -> ! {
    panic!("debug panic requested");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_failures_are_told_in_the_words_of_08_2_12() {
        let data = Path::new(r"C:\data");
        let logs = Path::new(r"C:\data\logs");
        let newer = database_problem(
            &StoreError::NewerSchema {
                found: 999,
                known: 1,
            },
            data,
            logs,
        );
        assert!(newer.starts_with("База создана более новой версией HiddenPool (схема 999)"));
        let corrupted = database_problem(&StoreError::Corrupted("x".into()), data, logs);
        assert!(corrupted.starts_with("База данных повреждена"));
        assert!(corrupted.contains(r"C:\data\hiddenpool.db"));
        assert!(!newer.contains("schema") && !corrupted.contains("corrupted"));
    }
}
