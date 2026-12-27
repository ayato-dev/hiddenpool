//! Logs (01 §12.1), one file a day: `logs\app.YYYY-MM-DD.log` of the application, seven of
//! them, and `logs\workers\<route>.YYYY-MM-DD.log` of every network process, three of each.

use std::path::Path;

use hp_domain::settings::LogLevel;
use tracing::Subscriber;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Registry, fmt, reload};

const FILE_SUFFIX: &str = "log";

/// Flushes the log file when dropped; keep it until the end of `main`.
#[derive(Debug)]
pub struct LogGuard {
    _worker: WorkerGuard,
    level: LevelControl,
}

impl LogGuard {
    pub fn level_control(&self) -> LevelControl {
        self.level.clone()
    }
}

/// Changes what the running log lets through.
#[derive(Debug, Clone)]
pub struct LevelControl {
    filter: FilterHandle,
    env: Option<String>,
}

impl LevelControl {
    pub fn set(&self, level: LogLevel) {
        if let Err(e) = self.filter.reload(filter_for(level, self.env.as_deref())) {
            tracing::warn!(error = %e, "cannot change the log level");
        }
    }
}

fn level_name(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Error => "error",
        LogLevel::Warn => "warn",
        LogLevel::Info => "info",
        LogLevel::Debug => "debug",
        LogLevel::Trace => "trace",
    }
}

/// `HIDDENPOOL_LOG` (`EnvFilter` syntax) wins over the `log.level` of `settings.toml`; a value
/// that does not parse is ignored.
pub fn filter_for(level: LogLevel, env: Option<&str>) -> EnvFilter {
    env.and_then(|text| EnvFilter::try_new(text).ok())
        .unwrap_or_else(|| EnvFilter::new(level_name(level)))
}

type FilterHandle = reload::Handle<EnvFilter, Registry>;

/// Whose log it is.
struct Journal<'a> {
    folder: &'a Path,
    name: &'a str,
    kept_files: usize,
}

impl<'a> Journal<'a> {
    fn application(folder: &'a Path) -> Self {
        Self {
            folder,
            name: "app",
            kept_files: 7,
        }
    }
}

fn build(
    journal: &Journal<'_>,
    filter: EnvFilter,
) -> anyhow::Result<(impl Subscriber + Send + Sync, WorkerGuard, FilterHandle)> {
    // The library looks for old files before it creates the folder, and complains on stderr.
    std::fs::create_dir_all(journal.folder)?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(journal.name)
        .filename_suffix(FILE_SUFFIX)
        .max_log_files(journal.kept_files)
        .build(journal.folder)?;
    let (writer, worker) = tracing_appender::non_blocking(appender);
    let file = fmt::layer().with_writer(writer).with_ansi(false);
    // Debug builds also write to the console.
    let console = cfg!(debug_assertions).then(|| fmt::layer().with_writer(std::io::stderr));
    let (filter, handle) = reload::Layer::new(filter);
    let subscriber = tracing_subscriber::registry()
        .with(filter)
        .with(file)
        .with(console);
    Ok((subscriber, worker, handle))
}

/// Installs the global subscriber, the one piece of global state the app allows (01 §2.6).
pub fn init(logs_dir: &Path, level: LogLevel, env: Option<&str>) -> anyhow::Result<LogGuard> {
    install(&Journal::application(logs_dir), level, env)
}

/// The log of a network process. `folder` is for the logs of all of them.
pub fn init_worker(folder: &Path, route: &str, env: Option<&str>) -> anyhow::Result<LogGuard> {
    let journal = Journal {
        folder,
        name: route,
        kept_files: 3,
    };
    install(&journal, LogLevel::Info, env)
}

fn install(journal: &Journal<'_>, level: LogLevel, env: Option<&str>) -> anyhow::Result<LogGuard> {
    let (subscriber, worker, filter) = build(journal, filter_for(level, env))?;
    subscriber.try_init()?;
    Ok(LogGuard {
        _worker: worker,
        level: LevelControl {
            filter,
            env: env.map(str::to_owned),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_from_settings_is_used_without_the_environment() {
        assert_eq!(filter_for(LogLevel::Debug, None).to_string(), "debug");
        assert_eq!(filter_for(LogLevel::Info, None).to_string(), "info");
    }

    #[test]
    fn environment_wins_over_settings_and_garbage_is_ignored() {
        assert_eq!(
            filter_for(LogLevel::Info, Some("hp_core=trace")).to_string(),
            "hp_core=trace"
        );
        assert_eq!(
            filter_for(LogLevel::Warn, Some("=== not a filter ==")).to_string(),
            "warn"
        );
    }

    #[test]
    fn events_land_in_a_dated_file_with_utc_time_level_and_fields() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        let (subscriber, worker, _) = build(
            &Journal::application(&logs),
            filter_for(LogLevel::Info, None),
        )
        .unwrap();
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(step = "settings", "startup step");
            tracing::debug!("below the level");
        });
        drop(worker);
        let files: Vec<_> = std::fs::read_dir(&logs)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(files.len(), 1, "{files:?}");
        let name = &files[0];
        assert!(
            name.starts_with("app.") && name.to_lowercase().ends_with(".log"),
            "{name}"
        );
        let text = std::fs::read_to_string(logs.join(name)).unwrap();
        assert!(
            text.contains("startup step") && text.contains("step=\"settings\""),
            "{text}"
        );
        assert!(text.contains(" INFO ") && text.contains('Z'), "{text}");
        assert!(!text.contains("below the level"));
    }

    #[test]
    fn the_running_log_follows_a_new_level() {
        let dir = tempfile::tempdir().unwrap();
        let (subscriber, worker, filter) = build(
            &Journal::application(dir.path()),
            filter_for(LogLevel::Info, None),
        )
        .unwrap();
        let level = LevelControl { filter, env: None };
        tracing::subscriber::with_default(subscriber, || {
            tracing::debug!("before");
            level.set(LogLevel::Debug);
            tracing::debug!("after");
        });
        drop(worker);
        let file = std::fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        assert!(text.contains("after") && !text.contains("before"), "{text}");
    }
}
