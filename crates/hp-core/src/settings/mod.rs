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
                }),
            }),
        }
    }

    /// Reads both halves: `settings.toml` (see [`load_file_settings`]) and the database keys.
    /// The file result is returned too, so the caller can log what was corrected or moved.
    pub async fn load(store: &Store, path: PathBuf) -> Result<(Self, FileSettingsLoad), CoreError> {
        let read_path = path.clone();
        let loaded = tokio::task::spawn_blocking(move || load_file_settings(&read_path))
            .await
            .map_err(|e| hp_store::StoreError::Task(e.to_string()))?;
        let repo = store.settings();
        let db = repo.get().await?;
        let service = Self::new(repo, path, loaded.settings.clone(), db);
        service.inner.state.lock().await.corrections = loaded.corrections.clone();
        Ok((service, loaded))
    }

    pub async fn view(&self) -> GeneralSettingsView {
        view_of(&*self.inner.state.lock().await)
    }

    /// Replaces the given halves and bumps the revision. The halves live in different stores
    /// and are not saved atomically: both are checked first, then the file is written (atomic
    /// rename), then the database. A database failure after the file was written leaves the
    /// file ahead and is reported to the caller, who can repeat the call.
    pub async fn set(&self, request: SettingsGeneralSet) -> Result<GeneralSettingsView, CoreError> {
        if let Some(db) = &request.db {
            db.validate()?;
        }
        let mut state = self.inner.state.lock().await;
        let mut bumped = false;
        if let Some(file) = request.file {
            let (file, corrections) = file.clamped();
            let path = self.inner.path.clone();
            let to_save = file.clone();
            tokio::task::spawn_blocking(move || save_file_settings(&path, &to_save))
                .await
                .map_err(|e| hp_store::StoreError::Task(e.to_string()))??;
            state.file = file;
            state.corrections = corrections;
            state.revision += 1;
            bumped = true;
        }
        if let Some(db) = request.db {
            self.inner.repo.put(&db).await?;
            state.db = db;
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
