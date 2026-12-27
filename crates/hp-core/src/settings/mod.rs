//! The settings service: `settings.toml` and the database keys behind one revision counter.

mod file;

use std::path::PathBuf;
use std::sync::Arc;

use hp_domain::command::settings::{GeneralSettingsView, SettingsGeneralSet};
use hp_domain::settings::{Correction, FileSettings, Settings};
use hp_store::{SettingsRepo, Store};
use tokio::sync::Mutex;

use crate::error::CoreError;

pub use file::{FileSettingsLoad, load_file_settings, save_file_settings};

#[derive(Debug)]
struct State {
    file: FileSettings,
    db: Settings,
    revision: u64,
    corrections: Vec<Correction>,
    /// The file has settings nobody could read at the start: it stays as it is.
    is_file_out_of_reach: bool,
}

#[derive(Debug)]
struct Inner {
    repo: SettingsRepo,
    path: PathBuf,
    state: Mutex<State>,
}

/// A cheap handle; clones share one state.
#[derive(Debug, Clone)]
pub struct SettingsService {
    inner: Arc<Inner>,
}

impl SettingsService {
    #[must_use]
    pub fn new(repo: SettingsRepo, path: PathBuf, file: FileSettings, db: Settings) -> Self {
        Self {
            inner: Arc::new(Inner {
                repo,
                path,
                state: Mutex::new(State {
                    file,
                    db,
                    revision: 0,
                    corrections: Vec::new(),
                    is_file_out_of_reach: false,
                }),
            }),
        }
    }

    /// Builds the service from an already read `settings.toml` and the database keys.
    /// The file is read by the caller first because its log level is needed before the
    /// database is opened (01 §9.1, steps 4 and 5).
    pub async fn open(
        store: &Store,
        path: PathBuf,
        loaded: FileSettingsLoad,
    ) -> Result<Self, CoreError> {
        let repo = store.settings();
        let db = repo.get().await?;
        let service = Self::new(repo, path, loaded.settings, db);
        {
            let mut state = service.inner.state.lock().await;
            state.corrections = loaded.corrections;
            state.is_file_out_of_reach = loaded.is_out_of_reach;
        }
        Ok(service)
    }

    pub async fn view(&self) -> GeneralSettingsView {
        view_of(&*self.inner.state.lock().await)
    }

    /// Merges the given patches into the current halves and bumps the revision. Both halves
    /// are computed and checked first. They live in different stores and are not saved
    /// atomically: the database goes first and the file, the cheaper one to repeat, second. A
    /// failure of the second leaves the first saved; the revision already moved then, which
    /// the caller sees through [`Self::view`]. A file nobody could read at the start is not written
    /// at all: what it would have is true until the end of the program.
    pub async fn set(&self, request: SettingsGeneralSet) -> Result<GeneralSettingsView, CoreError> {
        let mut state = self.inner.state.lock().await;
        let db = request
            .db
            .as_ref()
            .map(|patch| state.db.patched(patch))
            .transpose()?;
        let file = request
            .file
            .as_ref()
            .map(|patch| state.file.patched(patch))
            .transpose()?;
        let mut bumped = false;
        if let Some(db) = db {
            self.inner.repo.put(&db).await?;
            state.db = db;
            state.revision += 1;
            bumped = true;
        }
        if let Some((file, corrections)) = file {
            if !state.is_file_out_of_reach {
                let path = self.inner.path.clone();
                let to_save = file.clone();
                let save = move || save_file_settings(&path, &to_save);
                let saved = tokio::task::spawn_blocking(save).await;
                saved.map_err(|e| hp_store::StoreError::Task(e.to_string()))??;
            }
            state.file = file;
            state.corrections = corrections;
            if !bumped {
                state.revision += 1;
            }
        }
        Ok(view_of(&state))
    }
}

fn view_of(state: &State) -> GeneralSettingsView {
    GeneralSettingsView {
        file: state.file.clone(),
        db: state.db.clone(),
        revision: state.revision,
        corrections: state.corrections.clone(),
    }
}
