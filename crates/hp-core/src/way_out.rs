//! The way the program itself goes online: straight, or through the proxy chosen in the
//! settings (03 §10).

use std::sync::{Arc, Mutex, PoisonError};

use hp_engines::{Line, NoLine, Opening, WayOut};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::network::NetworkService;
use crate::settings::SettingsService;

/// A cheap handle; clones share one state.
#[derive(Debug, Clone)]
pub(crate) struct ProgramWay {
    settings: SettingsService,
    network: NetworkService,
    /// Ends the lines opened so far.
    left: Arc<Mutex<CancellationToken>>,
}

impl ProgramWay {
    pub fn new(settings: SettingsService, network: NetworkService) -> Self {
        Self {
            settings,
            network,
            left: Arc::default(),
        }
    }

    /// Another way has been chosen: whatever is being loaded goes on along the new one.
    pub fn leave(&self) {
        std::mem::take(&mut *self.lock()).cancel();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CancellationToken> {
        self.left.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl WayOut for ProgramWay {
    fn open(&self) -> Opening<'_> {
        Box::pin(async {
            // Taken before the setting is read: a choice made in between must not be missed.
            let left = self.lock().clone();
            let Some(route_id) = self.settings.view().await.db.network_app_route else {
                return Line::straight(left);
            };
            let entrance = self.network.open(route_id, Uuid::new_v4(), false).await;
            let entrance = entrance.map_err(|problem| NoLine(format!("{problem:?}")))?;
            Line::through(entrance.record.port, left, entrance)
        })
    }
}
