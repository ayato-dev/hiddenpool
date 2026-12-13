//! The settings service: `settings.toml` and the database keys behind one revision counter.

use std::sync::Arc;

use hp_domain::command::settings::{GeneralSettingsView, SettingsGeneralSet};
use hp_domain::settings::{Correction, FileSettings, Settings};
use hp_store::SettingsRepo;
use tokio::sync::Mutex;

use crate::error::CoreError;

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
    state: Mutex<State>,
}

/// A cheap handle; clones share one state.
#[derive(Debug, Clone)]
pub struct SettingsService {
    inner: Arc<Inner>,
}

impl SettingsService {
    #[must_use]
    pub fn new(repo: SettingsRepo, file: FileSettings, db: Settings) -> Self {
        Self {
            inner: Arc::new(Inner {
                repo,
                state: Mutex::new(State {
                    file,
                    db,
                    revision: 0,
                    corrections: Vec::new(),
                }),
            }),
        }
    }

    pub async fn view(&self) -> GeneralSettingsView {
        view_of(&*self.inner.state.lock().await)
    }

    /// Replaces the given halves and bumps the revision.
    pub async fn set(&self, request: SettingsGeneralSet) -> Result<GeneralSettingsView, CoreError> {
        let mut state = self.inner.state.lock().await;
        if let Some(db) = request.db {
            db.validate()?;
            self.inner.repo.put(&db).await?;
            state.db = db;
        }
        if let Some(file) = request.file {
            let (file, corrections) = file.clamped();
            state.file = file;
            state.corrections = corrections;
        }
        state.revision += 1;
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
