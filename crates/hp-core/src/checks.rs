//! Checks of proxies (03 §8): on demand, before a launch, and what is remembered of them.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hp_domain::event::CoreEvent;
use hp_domain::route::{CheckReport, DatagramCheck, Exit, HopProblem};
use hp_domain::session::LaunchProblem;
use hp_domain::{Clock, RouteId};
use hp_ipc::worker::CheckDepth;
use hp_store::Store;
use tokio::sync::{Mutex as AsyncMutex, Semaphore, broadcast};

use crate::network::NetworkService;
use crate::places::Places;

/// Profiles opened one after another go by one check.
const FRESH_MS: i64 = 10 * 60 * 1000;
const AT_ONCE: usize = 8;

struct Inner {
    store: Store,
    network: NetworkService,
    places: Places,
    clock: Arc<dyn Clock>,
    events: broadcast::Sender<CoreEvent>,
    slots: Semaphore,
    running: Mutex<HashSet<RouteId>>,
    /// One check of a route at a time: whoever comes second finds the result of the first.
    turns: Mutex<HashMap<RouteId, Arc<AsyncMutex<()>>>>,
}

/// A cheap handle; clones share one state.
#[derive(Clone)]
pub(crate) struct ChecksService {
    inner: Arc<Inner>,
}

impl ChecksService {
    pub fn new(
        store: Store,
        network: NetworkService,
        places: Places,
        clock: Arc<dyn Clock>,
        events: broadcast::Sender<CoreEvent>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                store,
                network,
                places,
                clock,
                events,
                slots: Semaphore::new(AT_ONCE),
                running: Mutex::default(),
                turns: Mutex::default(),
            }),
        }
    }

    /// The routes that are being checked now.
    pub fn running(&self) -> Vec<RouteId> {
        lock(&self.inner.running).iter().copied().collect()
    }

    /// Answers at once; the list of routes tells the results.
    pub fn begin(&self, ids: Vec<RouteId>) {
        self.inner.places.bring();
        for id in ids {
            if !lock(&self.inner.running).insert(id) {
                continue;
            }
            let this = self.clone();
            tokio::spawn(async move {
                let slot = this.inner.slots.acquire().await;
                let turn = this.turn(id);
                let turn = turn.lock().await;
                let checked = this.check(id, CheckDepth::Full).await;
                drop((turn, slot));
                lock(&this.inner.running).remove(&id);
                if let Err(problem) = checked {
                    tracing::warn!(route = %id, ?problem, "a route was not checked");
                }
                this.tell();
            });
        }
        self.tell();
    }

    /// What is known of the route, asked anew when it is not fresh.
    pub async fn for_launch(&self, id: RouteId) -> Result<CheckReport, LaunchProblem> {
        self.inner.places.bring();
        let turn = self.turn(id);
        let _turn = turn.lock().await;
        let last = self.inner.store.routes().get(id).await.map_err(|error| {
            tracing::error!(%error, route = %id, "a route cannot be read");
            LaunchProblem::Internal
        })?;
        if let Some(report) = last.last_check
            && matches!(report.exit, Exit::Known { .. })
            && self.inner.clock.now_ms() - report.checked_at < FRESH_MS
        {
            return Ok(report);
        }
        let report = self.check(id, CheckDepth::Launch).await?;
        self.tell();
        Ok(report)
    }

    async fn check(&self, id: RouteId, depth: CheckDepth) -> Result<CheckReport, LaunchProblem> {
        let inner = &self.inner;
        let now = inner.clock.now_ms();
        let mut report = match inner.network.check(id, depth, now).await {
            Ok(report) => report,
            // The proxy did not even let the route start.
            Err(LaunchProblem::Proxy { hop, reason }) => CheckReport {
                checked_at: now,
                exit: Exit::Unknown { answers: 0 },
                ipv6: None,
                latency_ms: None,
                datagrams: DatagramCheck::No,
                problem: Some(HopProblem {
                    hop,
                    problem: reason,
                }),
                place: None,
            },
            Err(problem) => return Err(problem),
        };
        if let Some(ip) = report.ip() {
            report.place = inner.places.find(ip).await.ok().flatten();
        }
        // A route removed meanwhile is no reason to fail.
        if let Err(error) = inner.store.routes().note_check(id, report.clone()).await {
            tracing::info!(%error, route = %id, "a check is not remembered");
        }
        Ok(report)
    }

    fn turn(&self, id: RouteId) -> Arc<AsyncMutex<()>> {
        Arc::clone(lock(&self.inner.turns).entry(id).or_default())
    }

    fn tell(&self) {
        let _ = self.inner.events.send(CoreEvent::RoutesChanged);
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}
