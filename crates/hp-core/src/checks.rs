//! Checks of proxies (03 §8): on demand, before a launch, and what is remembered of them.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hp_domain::event::CoreEvent;
use hp_domain::route::{CheckReport, DatagramCheck, Exit, HopProblem, Place, Proxy, Way};
use hp_domain::session::LaunchProblem;
use hp_domain::{Clock, RouteId};
use hp_fingerprint::agreed;
use hp_ipc::worker::{CheckDepth, RouteCheck};
use hp_store::Store;
use tokio::sync::{Mutex as AsyncMutex, Semaphore, broadcast};
use tokio::time::timeout;
use uuid::Uuid;

use crate::network::NetworkService;
use crate::places::Places;
use crate::tools::ToolsService;

/// Profiles opened one after another go by one check.
const FRESH_MS: i64 = 10 * 60 * 1000;
/// A VPN of the computer itself may be switched on at any moment.
const FRESH_DIRECT_MS: i64 = 15 * 1000;
/// Without an answer Windows tells the time zone, so nobody has to wait long.
const DIRECT_ANSWERS: Duration = Duration::from_secs(8);
const AT_ONCE: usize = 8;

struct Inner {
    store: Store,
    network: NetworkService,
    places: Places,
    tools: ToolsService,
    clock: Arc<dyn Clock>,
    events: broadcast::Sender<CoreEvent>,
    slots: Semaphore,
    running: Mutex<HashSet<RouteId>>,
    /// The proxy of Windows at the last start without a proxy.
    system_proxy: Mutex<Option<Proxy>>,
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
        tools: ToolsService,
        clock: Arc<dyn Clock>,
        events: broadcast::Sender<CoreEvent>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                store,
                network,
                places,
                tools,
                clock,
                events,
                slots: Semaphore::new(AT_ONCE),
                running: Mutex::default(),
                system_proxy: Mutex::default(),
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
        self.bring_places();
        for id in ids {
            if !lock(&self.inner.running).insert(id) {
                continue;
            }
            let this = self.clone();
            tokio::spawn(async move {
                let slot = this.inner.slots.acquire().await;
                let turn = this.turn(id);
                let turn = turn.lock().await;
                let checked = this.check(id, CheckDepth::Full, Uuid::nil()).await;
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
    /// `listener_id`: the entrance the profile is going to have.
    pub async fn for_launch(
        &self,
        id: RouteId,
        listener_id: Uuid,
    ) -> Result<CheckReport, LaunchProblem> {
        self.bring_places();
        let turn = self.turn(id);
        let _turn = turn.lock().await;
        let last = self.inner.store.routes().get(id).await.map_err(|error| {
            tracing::error!(%error, route = %id, "a route cannot be read");
            LaunchProblem::Internal
        })?;
        let fresh = match last.way {
            Way::Direct if self.is_same_computer() => FRESH_DIRECT_MS,
            // In Tor every entrance has an address of its own.
            Way::Direct | Way::Tor(_) => 0,
            _ => FRESH_MS,
        };
        self.inner.tools.ready(last.way.program()).await?;
        if let Some(report) = last.last_check
            && matches!(report.exit, Exit::Known { .. })
            && self.inner.clock.now_ms() - report.checked_at < fresh
        {
            return Ok(report);
        }
        let checked = self.check(id, CheckDepth::Launch, listener_id);
        let report = if id == RouteId::DIRECT {
            let checked = timeout(DIRECT_ANSWERS, checked).await;
            checked.map_err(|_late| LaunchProblem::ExitUnknown)??
        } else {
            checked.await?
        };
        self.tell();
        Ok(report)
    }

    /// Where this computer goes online from, as somebody has seen it not before `since`.
    pub async fn exit_since(
        &self,
        since: i64,
        listener_id: Uuid,
    ) -> Result<CheckReport, LaunchProblem> {
        let turn = self.turn(RouteId::DIRECT);
        let _turn = turn.lock().await;
        // All open profiles lose their address together, and one check is enough for them.
        let way = self.inner.store.routes().get(RouteId::DIRECT).await;
        let last = way.ok().and_then(|way| way.last_check);
        if let Some(last) = last.filter(|last| last.checked_at >= since && last.ip().is_some()) {
            return Ok(last);
        }
        let checked = self.check(RouteId::DIRECT, CheckDepth::Launch, listener_id);
        let checked = timeout(DIRECT_ANSWERS, checked).await;
        checked.map_err(|_late| LaunchProblem::ExitUnknown)?
    }

    /// Whether Windows sends its programs the same way as the last time somebody asked.
    fn is_same_computer(&self) -> bool {
        let now = self.inner.network.system_proxy();
        let before = std::mem::replace(&mut *lock(&self.inner.system_proxy), now.clone());
        before == now
    }

    /// Gets the base of places in the background when somebody needs it.
    fn bring_places(&self) {
        if self.inner.places.is_wanted() {
            let this = self.clone();
            tokio::spawn(async move {
                if this.inner.places.bring().await {
                    this.find_missing_places().await;
                }
            });
        }
    }

    /// The first proxies are checked before the base is here. Their places are told as soon as
    /// it comes.
    async fn find_missing_places(&self) {
        let routes = self.inner.store.routes();
        let cards = match routes.list().await {
            Ok(cards) => cards,
            Err(error) => {
                tracing::warn!(%error, "the places of proxies stay unknown");
                return;
            }
        };
        for card in cards {
            // A check that goes on now writes its own report.
            let turn = self.turn(card.id);
            let _turn = turn.lock().await;
            // A route removed meanwhile needs no place.
            let Ok(card) = routes.get(card.id).await else {
                continue;
            };
            let Some(mut report) = card.last_check.filter(|last| last.place.is_none()) else {
                continue;
            };
            let Some(ip) = report.ip() else { continue };
            report.place = self.inner.places.find(ip).await.ok().flatten();
            if let Err(error) = routes.note_check(card.id, report).await {
                tracing::info!(%error, "a place is not remembered");
            }
        }
        self.tell();
    }

    async fn check(
        &self,
        id: RouteId,
        depth: CheckDepth,
        listener_id: Uuid,
    ) -> Result<CheckReport, LaunchProblem> {
        let inner = &self.inner;
        let card = inner.store.routes().get(id).await.ok();
        let program = card.as_ref().and_then(|card| card.way.program());
        let last = card.and_then(|card| card.last_check);
        inner.tools.ready(program).await?;
        let now = inner.clock.now_ms();
        let wanted = RouteCheck {
            depth,
            now_ms: now,
            listener_id,
        };
        let mut report = match inner.network.check(id, wanted).await {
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
                told: Vec::new(),
                place: None,
            },
            Err(problem) => return Err(problem),
        };
        let told = std::mem::take(&mut report.told);
        if let Some(ip) = report.ip() {
            let ours = inner.places.find(ip).await.ok().flatten();
            // A proxy that changes its address may have shown them another one.
            let told = told.into_iter().filter(|told| told.ip == ip);
            let told: Vec<Place> = told.map(|told| told.place).collect();
            // Nobody has answered this time. An address does not move for that.
            let before = last.filter(|last| told.is_empty() && last.ip() == Some(ip));
            let before = before.and_then(|last| last.place);
            report.place = before.or_else(|| agreed(told, ours));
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
