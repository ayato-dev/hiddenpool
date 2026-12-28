//! The way the program itself goes online: straight, or through the proxy chosen in the
//! settings (03 §10).

use std::sync::Arc;

use hp_domain::RouteId;
use hp_engines::{Line, NoLine, Opening, WayOut};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::network::{NetworkService, Passage};
use crate::settings::SettingsService;

/// A cheap handle; clones share one state.
#[derive(Debug, Clone)]
pub(crate) struct ProgramWay {
    settings: SettingsService,
    network: NetworkService,
    lines: Arc<Mutex<Lines>>,
}

/// The lines opened so far, all of them along one way.
#[derive(Debug, Default)]
struct Lines {
    /// `None`: straight.
    route: Option<RouteId>,
    /// Ends them.
    left: CancellationToken,
}

impl ProgramWay {
    pub fn new(settings: SettingsService, network: NetworkService) -> Self {
        Self {
            settings,
            network,
            lines: Arc::default(),
        }
    }

    /// Answers with the way the settings tell and with the end of the lines along it. When it is
    /// another one than before, whatever is being loaded goes on along the new one.
    pub async fn follow(&self) -> (Option<RouteId>, CancellationToken) {
        let mut lines = self.lines.lock().await;
        // Read when nobody else is here: of two changes the later one counts.
        let route = self.settings.view().await.db.network_app_route;
        if lines.route != route {
            lines.route = route;
            std::mem::take(&mut lines.left).cancel();
        }
        (route, lines.left.clone())
    }
}

impl WayOut for ProgramWay {
    fn open(&self) -> Opening<'_> {
        Box::pin(async {
            let (route, left) = self.follow().await;
            let Some(route_id) = route else {
                return Line::straight(left);
            };
            let passage = Passage {
                datagrams: false,
                ipv6: true,
                approved: None,
            };
            let entrance = self.network.open(route_id, Uuid::new_v4(), passage);
            let entrance = entrance.await;
            let entrance = entrance.map_err(|problem| NoLine(format!("{problem:?}")))?;
            Line::through(entrance.record.port, left, entrance)
        })
    }
}
