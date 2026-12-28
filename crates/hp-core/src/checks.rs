//! Checks of proxies (03 §8): on demand, before a launch, and what is remembered of them.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hp_domain::event::CoreEvent;
use hp_domain::route::{
    Bare, CheckReport, DatagramCheck, Exit, HopProblem, Place, Proxy, RouteCard, Way,
};
use hp_domain::session::{Address, LaunchProblem};
use hp_domain::{Clock, RouteId};
use hp_fingerprint::agreed;
use hp_ipc::worker::{CheckDepth, RouteCheck};
use hp_platform::net::{is_virtual, own_ipv6, way_out};
use hp_platform::sync::lock;
use hp_store::Store;
use tokio::sync::{Mutex as AsyncMutex, OnceCell, Semaphore};
use tokio::time::{Instant, timeout};
use uuid::Uuid;

use crate::events::Events;
use crate::network::{Entrance, NetworkService};
use crate::places::Places;
use crate::settings::SettingsService;
use crate::tools::ToolsService;

/// Profiles opened one after another go by one check.
const FRESH_MS: i64 = 10 * 60 * 1000;
/// The same where the address may be another one at any moment.
const FRESH_RESTLESS_MS: i64 = 15 * 1000;
/// A proxy that has shown one address for so long keeps it. Those that lend the address of
/// somebody's home change it after minutes.
const STEADY_MS: i64 = 60 * 60 * 1000;
/// How long the address of this computer is remembered.
pub const REMEMBERED_MS: i64 = 10 * 60 * 1000;
/// Without an answer Windows tells the time zone, so nobody has to wait long.
const DIRECT_ANSWERS: Duration = Duration::from_secs(8);

struct Inner {
    store: Store,
    network: NetworkService,
    places: Places,
    tools: ToolsService,
    clock: Arc<dyn Clock>,
    events: Events,
    settings: SettingsService,
    /// As many at once as the settings allow.
    slots: OnceCell<Semaphore>,
    running: Mutex<HashSet<RouteId>>,
    /// How this computer went online at the last start without a proxy: the proxy of the system,
    /// and its address in its own network. `None`: there has been none since the program began.
    computer: Mutex<Option<(Option<Proxy>, Option<IpAddr>)>>,
    /// One check of a route at a time: whoever comes second finds the result of the first.
    turns: Turns<RouteId, Option<Broken>>,
    /// The last look at every way open profiles lead out by, with the moment it has begun: the
    /// clock of the computer may be set back meanwhile.
    looks: Turns<Uuid, Option<(Instant, CheckReport)>>,
    own: AsyncMutex<Option<Own>>,
}

/// The address sites see this computer under.
struct Own {
    /// `None`: nobody has told it.
    ip: Option<IpAddr>,
    asked_at: i64,
    /// Its address in its own network then. A VPN that is switched on or off changes both.
    here: Option<IpAddr>,
}

/// What a check before a launch has come to, if nobody opens after it, and when it has ended.
type Broken = (Instant, Result<CheckReport, LaunchProblem>);

/// A lock for every key somebody works with now, and what they leave to the next one.
struct Turns<K, T>(Mutex<HashMap<K, Arc<AsyncMutex<T>>>>);

impl<K: Copy + Eq + Hash, T: Default> Turns<K, T> {
    fn of(&self, key: K) -> Arc<AsyncMutex<T>> {
        let mut all = lock(&self.0);
        all.retain(|other, turn| *other == key || Arc::strong_count(turn) > 1);
        Arc::clone(all.entry(key).or_default())
    }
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
        events: Events,
        settings: SettingsService,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                store,
                network,
                places,
                tools,
                clock,
                events,
                settings,
                slots: OnceCell::new(),
                running: Mutex::default(),
                computer: Mutex::default(),
                turns: Turns(Mutex::default()),
                looks: Turns(Mutex::default()),
                own: AsyncMutex::default(),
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
                let slot = this.slots().await.acquire().await;
                let turn = this.inner.turns.of(id);
                let turn = turn.lock().await;
                let checked = this.check(id, CheckDepth::Full, Uuid::nil(), false).await;
                drop((turn, slot));
                lock(&this.inner.running).remove(&id);
                if let Err(problem) = checked {
                    tracing::warn!(route = %id, ?problem, "a route was not checked");
                }
                this.tell_of(id).await;
            });
        }
        self.tell();
    }

    async fn slots(&self) -> &Semaphore {
        let slots = async || {
            let limits = self.inner.settings.view().await.file.limits;
            Semaphore::new(limits.parallel_checks as usize)
        };
        self.inner.slots.get_or_init(slots).await
    }

    /// What is known of the route, asked anew when it is not fresh.
    /// `listener_id`: the entrance the profile is going to have. `is_vouched`: the person says that
    /// the way comes out at the address of its proxy, even if nobody can tell.
    pub async fn for_launch(
        &self,
        id: RouteId,
        listener_id: Uuid,
        is_vouched: bool,
    ) -> Result<CheckReport, LaunchProblem> {
        self.bring_places();
        let (asked, turn) = (Instant::now(), self.inner.turns.of(id));
        let mut turn = turn.lock().await;
        // Whoever has waited for a check does not wait once more for the same.
        if let Some((ended, broken)) = &*turn
            && *ended >= asked
        {
            return broken.clone();
        }
        let checked = self.find_out(id, listener_id, is_vouched).await;
        let is_broken = !checked.as_ref().is_ok_and(CheckReport::works);
        *turn = is_broken.then(|| (Instant::now(), checked.clone()));
        checked
    }

    async fn find_out(
        &self,
        id: RouteId,
        listener_id: Uuid,
        is_vouched: bool,
    ) -> Result<CheckReport, LaunchProblem> {
        let last = self.inner.store.routes().get(id).await.map_err(|error| {
            tracing::error!(%error, route = %id, "a route cannot be read");
            LaunchProblem::Internal
        })?;
        let fresh = match last.way {
            Way::Direct if self.is_same_computer() => FRESH_RESTLESS_MS,
            // In Tor every entrance has an address of its own.
            Way::Direct | Way::Tor(_) => 0,
            // A program that is switched off may let everything through past its server.
            _ if self.is_near(&last.way).await => 0,
            _ if self.is_steady(id).await => FRESH_MS,
            _ => FRESH_RESTLESS_MS,
        };
        self.inner.tools.ready(last.way.program()).await?;
        if let Some(report) = last.last_check
            && matches!(report.exit, Exit::Known { .. })
            && (0..fresh).contains(&(self.inner.clock.now_ms() - report.checked_at))
        {
            return Ok(report);
        }
        let checked = self.check(id, CheckDepth::Launch, listener_id, is_vouched);
        let report = if id == RouteId::DIRECT && !self.is_hidden() {
            let checked = timeout(DIRECT_ANSWERS, checked).await;
            checked.map_err(|_late| LaunchProblem::ExitUnknown)??
        } else {
            checked.await?
        };
        self.tell_of(id).await;
        Ok(report)
    }

    /// Whether every check so far has seen one and the same address of the way.
    pub async fn keeps_its_address(&self, id: RouteId) -> bool {
        let checks = self.inner.store.routes().checks(id).await;
        checks.is_ok_and(|checks| keeps_for(&checks).is_some())
    }

    /// Whether sites have seen one and the same address of the way for long enough to rely on it.
    async fn is_steady(&self, id: RouteId) -> bool {
        let checks = self.inner.store.routes().checks(id).await;
        checks.is_ok_and(|checks| is_steady(&checks))
    }

    /// Whether everything of this computer goes through a proxy or a VPN of the system. Then
    /// nobody sees its own address.
    pub fn is_hidden(&self) -> bool {
        self.inner.network.system_proxy().is_some() || way_out().is_some_and(is_virtual)
    }

    /// Whether the way is only a program that is switched on and off by hand: a proxy of this
    /// computer or of the home network, or the VPN of the system. Behind such a one a proxy
    /// elsewhere still hides everything.
    pub async fn is_near(&self, way: &Way) -> bool {
        let hops = match way {
            Way::Direct => {
                let proxy = self.inner.network.system_proxy();
                return match proxy {
                    Some(proxy) => proxy.is_near(),
                    None => way_out().is_some_and(is_virtual),
                };
            }
            Way::Proxy(proxy) => return proxy.is_near(),
            Way::Chain { hops } => hops,
            _ => return false,
        };
        for hop in hops {
            let hop = self.inner.store.routes().get(*hop).await;
            if !hop.is_ok_and(|card| matches!(&card.way, Way::Proxy(proxy) if proxy.is_near())) {
                return false;
            }
        }
        true
    }

    /// Only the address an open profile shows, as one service sees it. Costs next to nothing.
    pub async fn glance(&self, entrance: &Entrance) -> Result<CheckReport, LaunchProblem> {
        let wanted = self.wanted(CheckDepth::Glance, entrance.record.listener_id);
        let now = wanted.now_ms;
        broken_at(entrance.check(wanted).await, now)
    }

    /// What sites see of an open profile, as somebody has seen it not before `since`. Those
    /// that lead out together break off together, and one look is enough for them.
    pub async fn look(
        &self,
        entrance: &Entrance,
        since: Instant,
        is_tor: bool,
    ) -> Result<CheckReport, LaunchProblem> {
        let (listener_id, route_id) = (entrance.record.listener_id, entrance.record.route_id);
        // In Tor every entrance has an address of its own. Without a proxy each goes from the
        // address this computer had when it opened.
        let is_alone = is_tor || route_id == RouteId::DIRECT;
        let way_id = entrance.record.way_id;
        let key = if is_alone { listener_id } else { way_id };
        let look = self.inner.looks.of(key);
        let mut last = look.lock().await;
        if let Some((begun, report)) = &*last
            && *begun >= since
        {
            return Ok(report.clone());
        }
        let begun = Instant::now();
        let wanted = self.wanted(CheckDepth::Launch, listener_id);
        let now = wanted.now_ms;
        let checked = async { broken_at(entrance.check(wanted).await, now) };
        let mut report = if route_id == RouteId::DIRECT {
            let checked = timeout(DIRECT_ANSWERS, checked).await;
            checked.map_err(|_late| LaunchProblem::ExitUnknown)??
        } else {
            checked.await?
        };
        self.find_place(&mut report, None).await;
        // An open profile without a proxy may go out from where the computer was before.
        if route_id != RouteId::DIRECT
            && self.inner.network.is_current(route_id, way_id)
            && let Ok(card) = self.inner.store.routes().get(route_id).await
        {
            report.bare = self.bareness(&card, &report, false).await;
            if !entrance.record.ipv6 {
                // Nobody could ask by a way without it, and the next profile has to know.
                (report.ipv6, report.ipv6_country) = card
                    .last_check
                    .map_or_default(|last| (last.ipv6, last.ipv6_country));
            }
            self.remember(route_id, &report).await;
            self.tell_of(route_id).await;
        }
        *last = Some((begun, report.clone()));
        Ok(report)
    }

    /// Whether sites see this computer behind the way, as [`Bare`] says it.
    async fn bareness(&self, card: &RouteCard, report: &CheckReport, is_vouched: bool) -> Bare {
        if !report.works() || !self.is_beside(&card.way).await {
            return Bare::No;
        }
        // Many of them carry only IPv4, and IPv6 goes past their server.
        let six = own_ipv6().zip(report.ipv6.map(IpAddr::from));
        if six.is_some_and(|(own, shown)| is_one(own, shown)) {
            return Bare::Yes;
        }
        let place = report.place.as_ref();
        let compare = |own: Option<&Address>| {
            let bare = report.ips().iter().map(|ip| is_bare(own, *ip, place));
            bare.max().unwrap_or_default()
        };
        let own = self.own_address(REMEMBERED_MS).await;
        let mut bare = compare(own.as_ref());
        let own = own.and_then(|own| own.place);
        let is_abroad = own
            .zip(place)
            .is_some_and(|(own, place)| own.country != place.country);
        if bare == Bare::No && !is_abroad {
            // The computer may have come into another network since.
            bare = compare(self.own_address(0).await.as_ref());
        }
        if bare != Bare::Perhaps {
            return bare;
        }
        let is_same = |before: &CheckReport| {
            let places = before.place.as_ref().zip(report.place.as_ref());
            before.bare == Bare::Vouched
                && places.is_some_and(|(then, now)| now.shares_network(then))
        };
        let before = self.inner.store.routes().checks(card.id).await;
        let before = before.unwrap_or_default();
        let before = before.iter().find(|check| check.works());
        if is_vouched || before.is_some_and(is_same) {
            Bare::Vouched
        } else {
            Bare::Perhaps
        }
    }

    /// The address of this computer without any proxy, as somebody has seen it not longer ago than
    /// this. `None` when nobody knows it, or when the program itself may not go online without a
    /// proxy.
    pub async fn own_address(&self, not_older_than_ms: i64) -> Option<Address> {
        let settings = self.inner.settings.view().await;
        if self.is_hidden() || settings.db.network_app_route.is_some() {
            return None;
        }
        let mut own = self.inner.own.lock().await;
        let (now, here) = (self.inner.clock.now_ms(), way_out());
        if let Some(own) = &*own
            && (0..not_older_than_ms).contains(&(now - own.asked_at))
            && own.here == here
        {
            return self.placed(own.ip).await;
        }
        let wanted = self.wanted(CheckDepth::Glance, Uuid::nil());
        let seen = self.inner.network.check(RouteId::DIRECT, wanted);
        let seen = timeout(DIRECT_ANSWERS, seen).await;
        let seen = seen.ok().and_then(|(_, seen)| seen.ok());
        let ip = seen.and_then(|report| report.ip());
        *own = Some(Own {
            ip,
            asked_at: now,
            here,
        });
        self.placed(ip).await
    }

    async fn placed(&self, ip: Option<IpAddr>) -> Option<Address> {
        let ip = ip?;
        let place = self.inner.places.find(ip).await.ok().flatten();
        Some(Address { ip, place })
    }

    /// Whether the way is a program beside the profile that may let it out past its server.
    async fn is_beside(&self, way: &Way) -> bool {
        !matches!(way, Way::Direct) && self.is_near(way).await
    }

    fn wanted(&self, depth: CheckDepth, listener_id: Uuid) -> RouteCheck {
        RouteCheck {
            depth,
            now_ms: self.inner.clock.now_ms(),
            listener_id,
        }
    }

    /// Whether the system sends its programs the same way as the last time somebody asked.
    fn is_same_computer(&self) -> bool {
        let now = (self.inner.network.system_proxy(), way_out());
        let before = lock(&self.inner.computer).replace(now.clone());
        before == Some(now)
    }

    /// Gets the base of places in the background when somebody needs it.
    pub fn bring_places(&self) {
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
            let turn = self.inner.turns.of(card.id);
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
            self.compare_ipv6(&mut report).await;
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
        is_vouched: bool,
    ) -> Result<CheckReport, LaunchProblem> {
        let inner = &self.inner;
        let card = inner.store.routes().get(id).await.ok();
        let program = card.as_ref().and_then(|card| card.way.program());
        inner.tools.ready(program.clone()).await?;
        if let Some(card) = &card
            && self.is_beside(&card.way).await
        {
            // Asked meanwhile, so that nobody waits for it afterwards.
            let this = self.clone();
            tokio::spawn(async move { this.own_address(REMEMBERED_MS).await });
        }
        let wanted = self.wanted(depth, listener_id);
        let now = wanted.now_ms;
        let (mut way_id, mut checked) = inner.network.check(id, wanted).await;
        if let Err(LaunchProblem::NoProgram { .. }) = checked {
            // Not the one that was installed. By now it is on its way once more.
            inner.tools.ready(program).await?;
            (way_id, checked) = inner.network.check(id, wanted).await;
        }
        let mut report = broken_at(checked, now)?;
        let last = card.as_ref().and_then(|card| card.last_check.clone());
        self.find_place(&mut report, last).await;
        if let Some(card) = &card {
            report.bare = self.bareness(card, &report, is_vouched).await;
        }
        // The route may have been changed meanwhile, and this tells nothing about the new one.
        if inner.network.is_current(id, way_id) {
            self.remember(id, &report).await;
        }
        Ok(report)
    }

    /// Where the address is: as the services say, or our base.
    async fn find_place(&self, report: &mut CheckReport, last: Option<CheckReport>) {
        let told = std::mem::take(&mut report.told);
        let Some(ip) = report.ip() else { return };
        let ours = self.inner.places.find(ip).await.ok().flatten();
        // A proxy that changes its address may have shown them another one.
        let told = told.into_iter().filter(|told| told.ip == ip);
        let told: Vec<Place> = told.map(|told| told.place).collect();
        // Nobody has answered this time. An address does not move for that.
        let before = last.filter(|last| told.is_empty() && last.ip() == Some(ip));
        let before = before.and_then(|last| last.place);
        report.place = before.or_else(|| agreed(told, ours));
        self.compare_ipv6(report).await;
    }

    /// Whether the IPv6 of the way comes out in another country than the rest.
    async fn compare_ipv6(&self, report: &mut CheckReport) {
        let (Some(ip), Some(place)) = (report.ipv6, &report.place) else {
            return;
        };
        let there = self.inner.places.find(ip.into()).await.ok().flatten();
        let there = there.map(|there| there.country);
        report.ipv6_country = there.filter(|country| *country != place.country);
    }

    async fn remember(&self, id: RouteId, report: &CheckReport) {
        // A route removed meanwhile is no reason to fail.
        let routes = self.inner.store.routes();
        if let Err(error) = routes.note_check(id, report.clone()).await {
            tracing::info!(%error, route = %id, "a check is not remembered");
        }
    }

    fn tell(&self) {
        self.inner.events.tell(CoreEvent::RoutesChanged);
    }

    /// Tells what a check has found.
    async fn tell_of(&self, id: RouteId) {
        // One that is gone by now is gone from the list as well.
        let Ok(card) = self.inner.store.routes().get(id).await else {
            return self.tell();
        };
        let is_checking = lock(&self.inner.running).contains(&id);
        self.inner.events.tell(CoreEvent::RouteChecked {
            card: Box::new(card),
            is_checking,
        });
    }
}

/// Whether both are addresses of one computer.
fn is_one(own: IpAddr, shown: IpAddr) -> bool {
    match (own, shown) {
        // It has one after another, all from the network its provider gives its home (RFC 6177).
        (IpAddr::V6(own), IpAddr::V6(shown)) => {
            let home = |ip: Ipv6Addr| ip.to_bits() >> (128 - 56);
            home(own) == home(shown)
        }
        _ => own == shown,
    }
}

/// Whether the address a program beside a profile shows is the `own` one of this computer. The
/// provider of a computer may give it several of them.
pub fn is_bare(own: Option<&Address>, shown: IpAddr, place: Option<&Place>) -> Bare {
    let is_of_provider = |own: &Address| {
        let places = own.place.as_ref().zip(place);
        places.is_some_and(|(own, place)| own.shares_network(place))
    };
    match own {
        Some(own) if is_one(own.ip, shown) => Bare::Yes,
        Some(own) if !is_of_provider(own) => Bare::No,
        _ => Bare::Perhaps,
    }
}

fn is_steady(checks: &[CheckReport]) -> bool {
    keeps_for(checks).is_some_and(|time| time >= STEADY_MS)
}

/// How long, in milliseconds, all of the `checks` have seen one and the same address. `None` when
/// one of them has seen another. The latest comes first, and one without an answer tells nothing.
fn keeps_for(checks: &[CheckReport]) -> Option<i64> {
    let seen = || checks.iter().filter(|check| check.works());
    let (last, first) = (seen().next()?, seen().next_back()?);
    let is_known = matches!(last.exit, Exit::Known { .. });
    let is_one = is_known && seen().all(|check| check.exit == last.exit);
    is_one.then_some(last.checked_at - first.checked_at)
}

/// A proxy that did not even let the route start is a result of the check as well.
fn broken_at(
    checked: Result<CheckReport, LaunchProblem>,
    now: i64,
) -> Result<CheckReport, LaunchProblem> {
    match checked {
        Err(LaunchProblem::Proxy { hop, reason }) => Ok(CheckReport {
            checked_at: now,
            exit: Exit::Unknown { answers: 0 },
            ipv6: None,
            ipv6_country: None,
            latency_ms: None,
            datagrams: DatagramCheck::No,
            problem: Some(HopProblem {
                hop,
                problem: reason,
            }),
            bare: Bare::No,
            told: Vec::new(),
            place: None,
        }),
        checked => checked,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_address_of_the_same_provider_may_be_that_of_this_computer() {
        let address = |last: u8, country: &str, network: &str| Address {
            ip: [198, 51, 100, last].into(),
            place: serde_json::from_value(json!({ "country": country, "network": network })).ok(),
        };
        let own = address(1, "DE", "Home Net");
        for (shown, wanted) in [
            (address(1, "DE", "Home Net"), Bare::Yes),
            (address(2, "DE", "Home Net"), Bare::Perhaps),
            (address(2, "DE", "Example Net"), Bare::No),
            (address(2, "US", "Home Net"), Bare::No),
        ] {
            let bare = is_bare(Some(&own), shown.ip, shown.place.as_ref());
            assert_eq!(bare, wanted, "{shown:?}");
            assert_eq!(is_bare(None, shown.ip, shown.place.as_ref()), Bare::Perhaps);
        }
    }

    #[test]
    fn a_computer_has_many_addresses_of_ipv6() {
        let own: IpAddr = "2001:db8:1:2a00:1::7".parse().unwrap();
        for (shown, wanted) in [
            ("2001:db8:1:2a00:9:8:7:6", true),
            ("2001:db8:1:2a01::1", true),
            ("2001:db8:1:2b00::1", false),
            ("198.51.100.7", false),
        ] {
            assert_eq!(is_one(own, shown.parse().unwrap()), wanted, "{shown}");
        }
    }

    #[test]
    fn an_address_is_steady_when_nobody_has_seen_another_one_for_long() {
        const MINUTE: i64 = 60 * 1000;
        let one = Exit::Known {
            ip: [198, 51, 100, 1].into(),
        };
        let other = Exit::Known {
            ip: [198, 51, 100, 2].into(),
        };
        let silent = Exit::Unknown { answers: 0 };
        let changing = Exit::Changing {
            ips: vec![[198, 51, 100, 1].into(), [198, 51, 100, 2].into()],
        };
        let check = |(minute, exit): &(i64, &Exit)| CheckReport {
            checked_at: minute * MINUTE,
            exit: (*exit).clone(),
            ipv6: None,
            ipv6_country: None,
            latency_ms: None,
            datagrams: DatagramCheck::No,
            problem: None,
            bare: Bare::No,
            told: Vec::new(),
            place: None,
        };
        for (checks, wanted) in [
            (vec![], false),
            (vec![(90, &one)], false),
            (vec![(90, &one), (80, &one)], false),
            (vec![(90, &one), (30, &one)], true),
            (
                vec![(95, &silent), (90, &one), (30, &one), (0, &silent)],
                true,
            ),
            (vec![(90, &one), (60, &other), (30, &one)], false),
            (vec![(90, &changing), (30, &changing)], false),
        ] {
            let checks: Vec<CheckReport> = checks.iter().map(check).collect();
            assert_eq!(is_steady(&checks), wanted, "{checks:?}");
        }
    }
}
