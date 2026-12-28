//! The way the program itself goes online: through the proxy chosen in the settings, or as a
//! profile without a proxy does (03 §10).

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
            let (chosen, left) = self.follow().await;
            if chosen.is_none() && self.network.system_proxy().is_none() {
                return Line::straight(left);
            }
            let passage = Passage {
                datagrams: false,
                ipv6: true,
                approved: None,
            };
            let route_id = chosen.unwrap_or(RouteId::DIRECT);
            let entrance = self.network.open(route_id, Uuid::new_v4(), passage).await;
            let entrance = entrance.map_err(|problem| NoLine {
                cause: format!("{problem:?}"),
                is_proxied: chosen.is_some(),
            })?;
            let port = entrance.record.port;
            if chosen.is_some() {
                Line::through(port, left, entrance)
            } else {
                Line::as_the_system_asks(port, left, entrance)
            }
        })
    }
}
