//! Why the program did not start or had to stop (01 §9.1, 08 §2.12). The log gets the English
//! cause; the person reads what happened and what to do in their own language.

use std::path::{Path, PathBuf};

use hp_core::CoreError;
use hp_domain::backup::Copy;
use hp_domain::clock::{CivilUtc, civil_utc};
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
    #[error("a newer version has not taken the place of this one: {0:#}")]
    Update(anyhow::Error),
    #[cfg(target_os = "macos")]
    #[error("the program has not left this computer: {0:#}")]
    Removal(anyhow::Error),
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

    /// The copy of the database that could take the place of a broken one.
    pub fn remedy(&self) -> Option<Remedy> {
        let Self::Database { data, source, .. } = self else {
            return None;
        };
        if !matches!(**source, StoreError::Corrupted(_)) {
            return None;
        }
        let latest = hp_store::copies(data).into_iter().next()?;
        Some(Remedy {
            data: data.clone(),
            copy: latest,
        })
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
            Self::Folder(StartupProblem::NotMoved) => locale.text("start.not_moved").into_owned(),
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
            Self::Update(cause) => locale.fill("start.update", &[("error", &format!("{cause:#}"))]),
            #[cfg(target_os = "macos")]
            Self::Removal(cause) => {
                locale.fill("start.removal", &[("error", &format!("{cause:#}"))])
            }
            Self::Other(cause) => locale.fill("start.other", &[("error", &format!("{cause:#}"))]),
        }
    }
}

/// The latest copy of a broken database.
pub struct Remedy {
    data: PathBuf,
    copy: Copy,
}

impl Remedy {
    pub fn offer(&self, locale: Locale) -> String {
        let created_at = self.copy.created_at;
        let local = created_at + hp_platform::os::utc_offset_ms(created_at);
        let CivilUtc {
            year,
            month,
            day,
            hour,
            minute,
            ..
        } = civil_utc(local);
        let at = format!("{day:02}.{month:02}.{year} {hour:02}:{minute:02}");
        locale.fill("start.damaged_offer", &[("at", &at)])
    }

    /// Whether the next start gets it.
    pub fn take(&self) -> bool {
        let wanted = hp_store::want_back(&self.data, &self.copy.name);
        wanted
            .inspect_err(|error| tracing::error!(%error, "a copy of the database is not taken"))
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nobody can open the settings to choose a copy when the program does not start.
    #[tokio::test]
    async fn a_broken_database_comes_back_from_its_copy() {
        use std::sync::Arc;

        use hp_domain::SystemClock;
        use hp_domain::backup::CopyKind;
        use hp_domain::profile::{GroupName, LabelColor};
        use hp_store::Store;

        let folder = tempfile::tempdir().unwrap();
        let data = folder.path();
        let open = || Store::open(data, Arc::new(SystemClock));
        let store = open().await.unwrap();
        let name = GroupName::new("Kept").unwrap();
        store.groups().create(name, LabelColor::Blue).await.unwrap();
        store.back_up(data, CopyKind::Daily).await.unwrap();
        store.close().await.unwrap();
        std::fs::write(hp_store::database_path(data), "no database at all").unwrap();
        let broken = StartError::Database {
            data: data.to_path_buf(),
            logs: data.to_path_buf(),
            source: Box::new(open().await.unwrap_err()),
        };
        let remedy = broken.remedy().unwrap();
        assert!(!remedy.offer(Locale::Ru).contains("%{"));
        assert!(remedy.take());
        let store = open().await.unwrap();
        assert_eq!(
            store.groups().list().await.unwrap()[0].name.as_str(),
            "Kept"
        );
        // What was broken is still there for whoever can read it.
        let aside = std::fs::read_dir(data.join("backups").join("pre-restore")).unwrap();
        assert_eq!(aside.count(), 1);
        assert!(database(StoreError::WriterGone).remedy().is_none());
    }

    fn database(source: StoreError) -> StartError {
        StartError::Database {
            data: "data".into(),
            logs: "logs".into(),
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
        let place = Path::new("data").join("hiddenpool.db");
        assert!(damaged.contains(&place.display().to_string()) && damaged.contains("logs"));
    }

    #[test]
    fn nothing_is_left_to_fill_in_and_the_channel_has_its_own_code() {
        let folder = || PathBuf::from(r"C:\data");
        let errors = [
            StartupProblem::NotWritable(folder()).into(),
            StartupProblem::NetworkDrive(folder()).into(),
            StartupProblem::PortableFromTemp.into(),
            StartupProblem::NotMoved.into(),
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
