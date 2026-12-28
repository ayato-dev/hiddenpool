//! The application process, started in the order of 01 §9.1.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use hp_core::{
    AfterQuit, AppEnv, ControlServer, Core, CoreDeps, EngineIndex, FileSettingsLoad,
    SettingsService, load_file_settings,
};
use hp_domain::command::{Caller, CommandBus as _};
use hp_domain::event::CoreEvent;
use hp_domain::profile::{LabelColor, StageName};
use hp_domain::settings::Language;
use hp_domain::{Clock, SystemClock};
use hp_ipc::RpcClient;
use hp_ipc::control::{AppActivate, Hello, LONGEST_FRAME};
use hp_platform::PlatformError;
use hp_platform::instance::InstanceLock;
use hp_platform::keychain::SystemKeychain;
use hp_platform::paths::{DataRoots, startup_checks};
use hp_platform::pipe::PipeClient;
use hp_platform::private::{is_private, make_private};
use hp_store::Store;
use serde_json::json;
use tokio::runtime::Runtime;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;

use crate::args::Args;
use crate::locale::Locale;
use crate::logging::LevelControl;
use crate::output::err;
use crate::paths::{control_pipe_name, resolve_root};
use crate::start_error::{Remedy, StartError};
use crate::ui::{self, Start, StartupNotes};
use crate::uninstall::own_folders;
use crate::{after, crash, logging};

const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const LOG_ENV: &str = "HIDDENPOOL_LOG";
/// Tests and scripts set this to keep the screen free: no message boxes, no window on it, no
/// icon next to the clock and no sounds.
const HEADLESS_ENV: &str = "HIDDENPOOL_HEADLESS";
const SECOND_LAUNCH_TIMEOUT: Duration = Duration::from_secs(3);
const CONNECT_RETRY: Duration = Duration::from_millis(50);
/// Time for clients that are still talking to be answered when the application quits.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

/// Tells the person why the program stopped where they can see it: on stderr, and in a message
/// box unless the environment asks otherwise.
fn report(error: &StartError, locale: Locale) -> ExitCode {
    let text = error.explain(locale);
    err(&text);
    if !is_headless() {
        hp_platform::msgbox::error("HiddenPool", &text);
    }
    ExitCode::from(error.exit_code())
}

fn wants_back(copy: &Remedy, locale: Locale) -> bool {
    let [yes, no] = ["start.take_copy", "start.leave"].map(|key| locale.text(key));
    hp_platform::msgbox::ask("HiddenPool", &copy.offer(locale), [&yes, &no])
}

pub fn is_headless() -> bool {
    std::env::var_os(HEADLESS_ENV).is_some()
}

pub fn run(args: &Args) -> ExitCode {
    let mut locale = Locale::wanted(Language::System);
    let mut ended = start_and_serve(args, &mut locale);
    if let Err(error) = &ended
        && !is_headless()
        && let Some(copy) = error.remedy()
        && wants_back(&copy, locale)
        && copy.take()
    {
        // A process has one log and one report of a crash. The next one gets its own.
        ended = Ok(Some(AfterQuit::Restart));
    }
    let ended = ended.and_then(|after| match after {
        #[cfg(target_os = "macos")]
        Some(leaves @ AfterQuit::Remove { .. }) => {
            after::follow(leaves, args).map_err(StartError::Removal)
        }
        Some(update @ AfterQuit::Update { .. }) => {
            after::follow(update, args).map_err(StartError::Update)
        }
        Some(after) => Ok(after::follow(after, args)?),
        None => Ok(()),
    });
    match ended {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => report(&error, locale),
    }
}

/// The whole life of the program, and what is to come after it. `locale` becomes the language
/// of the settings once they are read.
fn start_and_serve(args: &Args, locale: &mut Locale) -> Result<Option<AfterQuit>, StartError> {
    let (data, mode) = resolve_root(args)?;
    // Step 1a: first of all, before keys and secrets exist in memory.
    let wer = hp_platform::dumps::no_heap_in_reports();
    let files = hp_platform::files::open_as_many_as_allowed();

    // Step 2.
    let roots = DataRoots::new(data.clone(), mode);
    let exe = std::env::current_exe().context("cannot find the program file")?;
    let exe_dir = exe.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    startup_checks(&roots, &exe_dir, &std::env::temp_dir())?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    crash::install(roots.crash_reports(), VERSION, Arc::clone(&clock));
    #[cfg(debug_assertions)]
    if matches!(args.command, Some(crate::args::Command::DebugPanic)) {
        debug_panic();
    }

    // Step 3.
    let lock = InstanceLock::try_acquire(&data).map_err(|source| StartError::Lock {
        data: data.clone(),
        source,
    })?;
    let Some(lock) = lock else {
        if args.background {
            // It is there, and nobody wants its window.
            return Ok(None);
        }
        return second_launch(&data).map(|()| None);
    };

    // Steps 4 and 5 run in the opposite order: the log level lives in settings.toml. The file
    // is read quietly first, and what it found is logged as soon as the log exists.
    let settings_path = data.join("settings.toml");
    let loaded = load_file_settings(&settings_path, clock.as_ref());
    *locale = Locale::wanted(loaded.settings.ui.language);
    let env_filter = std::env::var(LOG_ENV).ok();
    let log = logging::init(
        &roots.logs(),
        loaded.settings.log.level,
        env_filter.as_deref(),
    );
    if let Err(e) = &log {
        err(&format!("HiddenPool: no log file: {e:#}"));
    }
    tracing::info!(version = VERSION, step = "start", mode = ?mode, "HiddenPool starts");
    if let Err(e) = wer {
        tracing::warn!(error = %e, "crash reports may include the process heap");
    }
    if loaded.is_out_of_reach {
        tracing::warn!("settings.toml could not be read, defaults applied");
    }
    if let Err(error) = files {
        tracing::warn!(%error, "only a few files can be open at once");
    }
    if let Some(backup) = &loaded.damaged_backup {
        tracing::warn!(backup = %backup.display(), "settings.toml was damaged, defaults applied");
    }
    for correction in &loaded.corrections {
        tracing::warn!(key = %correction.key, value = %correction.value, "settings value corrected");
    }
    tracing::info!(step = "settings", "settings.toml read");
    let notes = StartupNotes {
        damaged_settings: loaded.damaged_backup.clone(),
        settings_out_of_reach: loaded.is_out_of_reach,
        copy_stayed: false,
        log_failed: log.is_err(),
        crashed_last_time: crash::take_news(&roots.crash_reports()),
    };
    crash::prune(&roots.crash_reports(), crash::KEPT_REPORTS);
    after::tidy(&exe);
    keep_from_others(&roots.data);
    if let Some(folder) = roots.mode.chosen_folder(&roots.data)
        && let Err(error) = hp_platform::installed::remember_data(&exe_dir, folder)
    {
        tracing::warn!(%error, "the uninstaller will not know where these data are");
    }

    // Step 6.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(core_threads())
        .thread_name("hp-core")
        .enable_all()
        .build()
        .context("cannot start the runtime")?;
    tracing::info!(step = "runtime", "tokio runtime started");
    let env = AppEnv {
        exe,
        roots,
        version: VERSION,
        commit: env!("HP_COMMIT"),
        built_at: built_at(),
    };
    let result = runtime
        .block_on(start_core(env.clone(), settings_path, loaded, clock))
        .and_then(|running| {
            if let Ok(log) = &log {
                let level = log.level_control();
                runtime.spawn(follow_log_level(running.core.clone(), level));
            }
            let shutdown = running.core.shutdown_signal().clone();
            let notes = StartupNotes {
                copy_stayed: running.has_copy_stayed,
                ..notes
            };
            show(args, &runtime, running, env, notes).map(|()| shutdown.after())
        });
    runtime.shutdown_timeout(Duration::from_secs(2));
    drop(lock);
    match &result {
        Ok(after) => tracing::info!(step = "stopped", ?after, "HiddenPool stopped"),
        Err(error) => tracing::error!(step = "stopped", %error, "HiddenPool stopped"),
    }
    result
}

/// Somebody else at this computer has no business in the `data`. What others have beside them stays
/// open to whom it was.
fn keep_from_others(data: &Path) {
    if is_private(data) {
        return;
    }
    for folder in own_folders(data) {
        // Whatever comes into it later is closed from the beginning.
        let made = std::fs::create_dir_all(&folder).map_err(PlatformError::from);
        if let Err(error) = made.and_then(|()| make_private(&folder)) {
            tracing::warn!(%error, "a folder with data cannot be closed");
        }
    }
    if !is_private(data) {
        tracing::warn!("other accounts of this computer can open the data");
    }
}

/// 01 §10.1: half of the logical cores, at least 2 and at most 8.
fn core_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(2, std::num::NonZero::get)
        .div_euclid(2)
        .clamp(2, 8)
}

/// When the program was built, from the build script.
fn built_at() -> Option<i64> {
    let seconds: i64 = env!("HP_BUILD_EPOCH").parse().ok()?;
    seconds.checked_mul(1000)
}

/// The core with its control channel.
pub(crate) struct Running {
    pub core: Core,
    pub control: ControlServer,
    pub activations: mpsc::UnboundedReceiver<()>,
    /// The person has wanted a copy in the place of the database, and it has not got there.
    pub has_copy_stayed: bool,
}

/// Steps 7 to 9. An error says why to stop.
pub(crate) async fn start_core(
    env: AppEnv,
    settings_path: PathBuf,
    loaded: FileSettingsLoad,
    clock: Arc<dyn Clock>,
) -> Result<Running, StartError> {
    // Step 7.
    let data = env.roots.data.clone();
    let store = Store::open(&data, Arc::clone(&clock))
        .await
        .map_err(|source| StartError::Database {
            data: data.clone(),
            logs: env.roots.logs(),
            source: source.into(),
        })?;
    tracing::info!(step = "database", "database opened");
    let has_copy_stayed = store.is_as_before();

    // Step 8.
    let settings = SettingsService::open(&store, settings_path, loaded)
        .await
        .context("cannot read the settings")?;
    let locale = Locale::wanted(settings.view().await.file.ui.language);
    store
        .stages()
        .add_defaults(default_stages(locale)?)
        .await
        .context("cannot create the first stages")?;
    let core = Core::start(CoreDeps::new(
        store,
        clock,
        settings,
        env,
        EngineIndex::embedded().context("the list of browsers is damaged")?,
        hp_platform::os::computer,
        Arc::new(SystemKeychain),
    ))
    .context("cannot start the core")?;
    tracing::info!(step = "core", "core started");

    // Step 9.
    let pipe = control_pipe_name(&data).context("cannot name the control channel")?;
    let (activated, activations) = mpsc::unbounded_channel();
    let control = ControlServer::spawn(
        core.clone(),
        &pipe,
        Box::new(move |argv| {
            tracing::info!(
                arguments = argv.len(),
                "activation requested by a second launch"
            );
            // Nobody listens any more while the program is quitting.
            let _ = activated.send(());
        }),
    )
    .map_err(|e| StartError::Channel(e.into()))?;
    tracing::info!(step = "control", "control channel is listening");
    Ok(Running {
        core,
        control,
        activations,
        has_copy_stayed,
    })
}

/// The stages of a new database, in the language of the interface (07 §3.17).
fn default_stages(locale: Locale) -> anyhow::Result<Vec<(StageName, LabelColor)>> {
    [
        ("stages.default.new", LabelColor::Gray),
        ("stages.default.warming", LabelColor::Orange),
        ("stages.default.ready", LabelColor::Green),
        ("stages.default.check", LabelColor::Yellow),
        ("stages.default.limited", LabelColor::Red),
    ]
    .into_iter()
    .map(|(key, color)| Ok((StageName::new(&locale.text(key))?, color)))
    .collect()
}

/// Step 10: the interface, until the core has shut down.
fn show(
    args: &Args,
    runtime: &Runtime,
    running: Running,
    env: AppEnv,
    notes: StartupNotes,
) -> Result<(), StartError> {
    let Running {
        core,
        control,
        activations,
        ..
    } = running;
    runtime.spawn(quit_on_signal(core.clone()));
    let logs = env.roots.logs();
    let shown = ui::run(Start {
        runtime: runtime.handle().clone(),
        settings: runtime.block_on(core.settings().view()),
        shutdown: core.shutdown_signal().clone(),
        core: Arc::new(core),
        activations,
        env,
        notes,
        background: args.background,
        headless: is_headless(),
    });
    runtime.block_on(control.shutdown(SHUTDOWN_GRACE));
    shown.map_err(|source| StartError::Window { logs, source })
}

/// Applies the log level from the settings whenever they change, whoever changes them.
async fn follow_log_level(core: Core, level: LevelControl) {
    let mut events = core.subscribe();
    loop {
        match events.recv().await {
            Ok(CoreEvent::SettingsChanged { .. }) | Err(RecvError::Lagged(_)) => {
                level.set(core.settings().view().await.file.log.level);
            }
            Ok(_) => {}
            Err(RecvError::Closed) => return,
        }
    }
}

async fn quit_on_signal(core: Core) {
    if let Err(e) = signal().await {
        tracing::warn!(error = %e, "cannot listen for signals to quit");
        return;
    }
    tracing::info!("a signal to quit received");
    hp_core::quit(&core, core.shutdown_signal(), Caller::System).await;
}

/// Ctrl+C in a terminal.
#[cfg(windows)]
async fn signal() -> std::io::Result<()> {
    tokio::signal::ctrl_c().await
}

/// Ctrl+C in a terminal, or a Mac that shuts down.
#[cfg(target_os = "macos")]
async fn signal() -> std::io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut ended = signal(SignalKind::terminate())?;
    tokio::select! {
        interrupted = tokio::signal::ctrl_c() => interrupted,
        _ = ended.recv() => Ok(()),
    }
}

/// A second launch asks the first to show itself (01 §9.2).
fn second_launch(data: &Path) -> Result<(), StartError> {
    // Not `args()`: that panics on an argument that is not valid Unicode.
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    // The person started this process, so it may put a window in front; the first instance may
    // not, unless this one passes the right on.
    hp_platform::desktop::hand_over_foreground();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("cannot start the runtime")?;
    // Either the channel stays silent for the whole time or the first instance fails the call:
    // in both cases it does not serve.
    runtime
        .block_on(async {
            tokio::time::timeout(SECOND_LAUNCH_TIMEOUT, activate_first(data, argv)).await
        })
        .unwrap_or_else(|elapsed| Err(elapsed.into()))
        .map_err(StartError::FirstInstanceHung)
}

async fn activate_first(data: &Path, argv: Vec<String>) -> anyhow::Result<()> {
    let name = control_pipe_name(data)?;
    // The first instance takes the lock before it opens the channel, so the pipe may not be
    // there yet.
    let pipe = loop {
        match PipeClient::connect(&name, SECOND_LAUNCH_TIMEOUT).await {
            Ok(pipe) => break pipe,
            Err(PlatformError::PipeNotFound) => tokio::time::sleep(CONNECT_RETRY).await,
            Err(e) => return Err(e.into()),
        }
    };
    let client = RpcClient::new(pipe, LONGEST_FRAME);
    let hello = json!(Hello::current(VERSION));
    client
        .call(hp_ipc::server::HELLO, hello, SECOND_LAUNCH_TIMEOUT)
        .await?;
    let activate = json!(AppActivate { argv });
    client
        .call(
            hp_ipc::control::APP_ACTIVATE,
            activate,
            SECOND_LAUNCH_TIMEOUT,
        )
        .await?;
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
