//! Why the program did not start or had to stop (01 §9.1, 08 §2.12). The log gets the English
//! cause; the person reads what happened and what to do in their own language.

use std::path::{Path, PathBuf};

use hp_core::CoreError;
use hp_platform::PlatformError;
use hp_platform::paths::StartupProblem;
use hp_store::StoreError;

use crate::locale::Locale;
use crate::ui::UiError;

/// Exit code when the `-ctl` channel cannot be opened (01 §7.1).
const EXIT_CONTROL_CHANNEL: u8 = 11;

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(transparent)]
    Folder(#[from] StartupProblem),
    #[error("cannot lock {}: {source}", data.display())]
    Lock {
        data: PathBuf,
        source: PlatformError,
    },
    #[error("the first instance does not serve: {0:#}")]
    FirstInstanceHung(anyhow::Error),
    #[error("cannot open the database: {source}")]
    Database {
        data: PathBuf,
        logs: PathBuf,
        source: Box<StoreError>,
    },
    #[error("cannot open the control channel: {0}")]
    Channel(Box<CoreError>),
    #[error("the interface failed: {source}")]
    Window { logs: PathBuf, source: UiError },
    /// The cause is all there is to say.
    #[error("{0:#}")]
    Other(#[from] anyhow::Error),
}

impl StartError {
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Channel(_) => EXIT_CONTROL_CHANNEL,
            _ => 1,
        }
    }

    pub fn explain(&self, locale: Locale) -> String {
        let shown = |path: &Path| path.display().to_string();
        match self {
            Self::Folder(StartupProblem::NotWritable(path)) => {
                locale.fill("start.not_writable", &[("path", &shown(path))])
            }
            Self::Folder(StartupProblem::NetworkDrive(path)) => {
                locale.fill("start.network_drive", &[("path", &shown(path))])
            }
            Self::Folder(StartupProblem::PortableFromTemp) => {
                locale.text("start.from_archive").into_owned()
            }
            Self::Lock { data, source } => locale.fill(
                "start.locked",
                &[("path", &shown(data)), ("error", &source.to_string())],
            ),
            Self::FirstInstanceHung(_) => locale.text("start.hung").into_owned(),
            Self::Database { data, logs, source } => match &**source {
                StoreError::ForeignFile(path) => {
                    locale.fill("start.foreign_file", &[("path", &shown(path))])
                }
                StoreError::NewerSchema { found, .. } => {
                    locale.fill("start.newer_database", &[("schema", &found.to_string())])
                }
                StoreError::Corrupted(_) => locale.fill(
                    "start.damaged_database",
                    &[
                        ("path", &shown(&hp_store::database_path(data))),
                        ("logs", &shown(logs)),
                    ],
                ),
                other => locale.fill(
                    "start.database",
                    &[
                        ("path", &shown(data)),
                        ("error", &other.to_string()),
                        ("logs", &shown(logs)),
                    ],
                ),
            },
            Self::Channel(source) => {
                locale.fill("start.channel", &[("error", &source.to_string())])
            }
            Self::Window { logs, .. } => locale.fill("start.window", &[("logs", &shown(logs))]),
            Self::Other(cause) => locale.fill("start.other", &[("error", &format!("{cause:#}"))]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database(source: StoreError) -> StartError {
        StartError::Database {
            data: r"C:\data".into(),
            logs: r"C:\data\logs".into(),
            source: Box::new(source),
        }
    }

    #[test]
    fn database_failures_are_told_in_plain_words() {
        let newer = StoreError::NewerSchema {
            found: 999,
            known: 1,
        };
        let newer = database(newer).explain(Locale::Ru);
        assert!(newer.starts_with("База создана более новой версией HiddenPool (схема 999)"));
        let damaged = database(StoreError::Corrupted("x".into())).explain(Locale::Ru);
        assert!(damaged.contains(r"C:\data\hiddenpool.db") && damaged.contains(r"C:\data\logs"));
    }

    #[test]
    fn nothing_is_left_to_fill_in_and_the_channel_has_its_own_code() {
        let folder = || PathBuf::from(r"C:\data");
        let errors = [
            StartupProblem::NotWritable(folder()).into(),
            StartupProblem::NetworkDrive(folder()).into(),
            StartupProblem::PortableFromTemp.into(),
            StartError::Lock {
                data: folder(),
                source: PlatformError::PipeNotFound,
            },
            StartError::FirstInstanceHung(anyhow::anyhow!("silence")),
            database(StoreError::ForeignFile(folder())),
            database(StoreError::WriterGone),
            StartError::Window {
                logs: folder(),
                source: UiError::Window("no driver".into()),
            },
            anyhow::anyhow!("anything").into(),
        ];
        for locale in [Locale::Ru, Locale::En] {
            for error in &errors {
                let text = error.explain(locale);
                assert!(
                    !text.contains("%{") && !text.starts_with("start."),
                    "{text}"
                );
                assert_eq!(error.exit_code(), 1);
            }
        }
        assert_eq!(
            StartError::Channel(CoreError::NoRuntime.into()).exit_code(),
            11
        );
    }
}
