//! Proxies as the core has them. Lives as long as the program.

use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::rc::Rc;

use gpui_kit::{Context, EventEmitter, Task};
use hp_domain::command::routes::{RouteList, RouteListOutput, RouteUpdate};
use hp_domain::command::subscriptions::SubscriptionList;
use hp_domain::engine::{EngineState, EngineVersion};
use hp_domain::error::CommandError;
use hp_domain::geo::GeoBaseState;
#[cfg(feature = "test-support")]
use hp_domain::route::CheckReport;
use hp_domain::route::{Place, RouteCard};
use hp_domain::subscription::SubscriptionCard;
use hp_domain::text::natural_key;
use hp_domain::{RouteId, SubscriptionId};

use crate::ui::core_link::CoreLink;
use crate::ui::exchange::{Edits, Reading, Reads};
use crate::ui::sounds::{self, Sound};

/// Proxies by name as people count, each found by its id in every row and every frame.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cards {
    all: Vec<RouteCard>,
    places: HashMap<RouteId, usize>,
}

impl From<Vec<RouteCard>> for Cards {
    fn from(mut all: Vec<RouteCard>) -> Self {
        all.sort_by_cached_key(|card| natural_key(card.name.as_str()));
        let places = all.iter().enumerate();
        let places = places.map(|(ix, card)| (card.id, ix)).collect();
        Self { all, places }
    }
}

impl Deref for Cards {
    type Target = [RouteCard];

    fn deref(&self) -> &Self::Target {
        &self.all
    }
}

pub struct ProxiesStore {
    core: CoreLink,
    /// Without the direct way. Shared, so that whoever shows them sees at once that they are still
    /// the same.
    cards: Rc<Cards>,
    /// Tells where this computer itself goes online from.
    direct: Option<RouteCard>,
    checking: HashSet<RouteId>,
    places: GeoBaseState,
    programs: Vec<EngineVersion>,
    subscriptions: Vec<SubscriptionCard>,
    refreshing: HashSet<SubscriptionId>,
    passwords_readable: bool,
    reads: Reads,
    edits: Edits,
}

/// The proxies have changed.
pub struct Changed;

impl EventEmitter<Changed> for ProxiesStore {}

impl ProxiesStore {
    pub fn new(core: CoreLink, cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            core,
            cards: Rc::default(),
            direct: None,
            checking: HashSet::new(),
            places: GeoBaseState::Missing,
            programs: Vec::new(),
            subscriptions: Vec::new(),
            refreshing: HashSet::new(),
            passwords_readable: true,
            reads: Reads::default(),
            edits: Edits::default(),
        };
        store.refresh(cx);
        store
    }

    pub fn cards(&self) -> &Rc<Cards> {
        &self.cards
    }

    pub fn card(&self, id: RouteId) -> Option<&RouteCard> {
        self.cards.get(*self.cards.places.get(&id)?)
    }

    /// Where a route was seen to go online from by the last check.
    pub fn place(&self, id: RouteId) -> Option<&Place> {
        let direct = self.direct.as_ref().filter(|direct| direct.id == id);
        let card = self.card(id).or(direct)?;
        card.last_check.as_ref()?.place.as_ref()
    }

    /// What the proxies are called, for the search among profiles.
    pub fn names(&self) -> HashMap<RouteId, String> {
        let names = self.cards.iter();
        names.map(|card| (card.id, card.name.to_string())).collect()
    }

    pub fn is_checking(&self, id: RouteId) -> bool {
        self.checking.contains(&id)
    }

    pub fn places(&self) -> &GeoBaseState {
        &self.places
    }

    pub fn subscriptions(&self) -> &[SubscriptionCard] {
        &self.subscriptions
    }

    pub fn is_refreshing(&self, id: SubscriptionId) -> bool {
        self.refreshing.contains(&id)
    }

    /// The program this way needs and does not have yet.
    pub fn missing_program(&self, card: &RouteCard) -> Option<&EngineVersion> {
        let needed = card.way.program()?;
        let mut programs = self.programs.iter();
        programs.find(|program| {
            program.engine == needed
                && program.recommended
                && program.state != EngineState::Installed
        })
    }

    pub fn passwords_readable(&self) -> bool {
        self.passwords_readable
    }

    pub fn reading(&self) -> &Reading {
        self.reads.reading()
    }

    /// Takes in a card the core has just answered with, before the next reading: a window about
    /// a new proxy opens at once.
    pub fn learn(&mut self, card: RouteCard, cx: &mut Context<Self>) {
        let mut cards = self.cards.to_vec();
        match self.cards.places.get(&card.id) {
            Some(&ix) => cards[ix] = card,
            None => cards.push(card),
        }
        self.cards = Rc::new(cards.into());
        self.reads.learn();
        cx.emit(Changed);
        cx.notify();
    }

    /// The same with a new subscription.
    pub fn learn_subscription(&mut self, card: SubscriptionCard, cx: &mut Context<Self>) {
        self.subscriptions.retain(|known| known.id != card.id);
        self.subscriptions.push(card);
        self.reads.learn();
        cx.emit(Changed);
        cx.notify();
    }

    /// Changes a proxy. `edit` gets it as the changes before this one have left it, and gives
    /// `None` when there is nothing to change.
    pub fn edit(
        &self,
        id: RouteId,
        edit: impl FnOnce(&RouteCard) -> Option<RouteUpdate> + 'static,
        cx: &Context<Self>,
    ) -> Task<Result<(), CommandError>> {
        let request = move |this: &Self| edit(this.card(id)?);
        self.edits.make(request, Self::learn, cx)
    }

    /// Reads everything again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.reads.begin() {
            return;
        }
        let answer = self.core.call(RouteList {});
        let subscriptions = self.core.call(SubscriptionList {});
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let subscriptions = subscriptions.await;
            if let Err(error) = &subscriptions {
                tracing::error!(%error, "cannot read the subscriptions");
            }
            let answer = answer.map(|routes| (routes, subscriptions.ok()));
            // The store lives as long as the program; there is nobody to tell after its end.
            let _ = this.update(cx, |this, cx| {
                if let Some((routes, subscriptions)) = this.reads.take(answer, "proxies") {
                    this.hear(&routes, cx);
                    this.take(routes);
                    if let Some(all) = subscriptions {
                        this.subscriptions = all.items;
                        this.refreshing = all.refreshing.into_iter().collect();
                    }
                }
                cx.emit(Changed);
                cx.notify();
                if this.reads.end() {
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn take(&mut self, answer: RouteListOutput) {
        let (direct, cards): (Vec<_>, Vec<_>) =
            answer.items.into_iter().partition(RouteCard::is_built_in);
        self.direct = direct.into_iter().next();
        self.cards = Rc::new(cards.into());
        self.checking = answer.checking.into_iter().collect();
        self.places = answer.places;
        self.programs = answer.programs;
        self.passwords_readable = answer.passwords_readable;
    }

    /// Whoever waits for the last check may look elsewhere.
    fn hear(&self, new: &RouteListOutput, cx: &mut gpui_kit::App) {
        if self.checking.is_empty() || !new.checking.is_empty() {
            return;
        }
        let checked = new
            .items
            .iter()
            .filter(|card| self.checking.contains(&card.id));
        let failed = |card: &RouteCard| card.last_check.as_ref().is_none_or(|last| !last.works());
        let sound = if checked.into_iter().any(failed) {
            Sound::Failed
        } else {
            Sound::Done
        };
        sounds::play(sound, cx);
    }

    /// As it is on the first day, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend_nothing(&mut self, cx: &mut Context<Self>) {
        self.cards = Rc::default();
        cx.emit(Changed);
        cx.notify();
    }

    /// Shows VPN servers instead of the proxies, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend_servers(&mut self, cx: &mut Context<Self>) {
        let subscription = serde_json::json!({
            "id": SubscriptionId::new(), "name": "Быстрый VPN", "host": "sub.example.net",
            "refresh_hours": 24, "fetched_at": 1_797_930_000_000_i64, "routes": 24, "gone": 1,
            "usage": { "used": 6_630_043_024_u64, "total": 107_374_182_400_u64,
                       "ends_at": 1_798_675_200_000_i64 }
        });
        let broken = serde_json::json!({
            "id": SubscriptionId::new(), "name": "Запасной", "host": "b.example", "routes": 3,
            "gone": 0, "refresh_hours": 24, "problem": { "problem": "refused", "status": 403 }
        });
        let known = [subscription, broken].map(serde_json::from_value::<SubscriptionCard>);
        self.subscriptions = known.into_iter().filter_map(Result::ok).collect();
        let mut cards = servers();
        for (card, report) in cards.iter_mut().zip(sample()).skip(1) {
            card.subscription = self.subscriptions.first().map(|known| known.id);
            card.last_check = report;
        }
        self.cards = Rc::new(cards.into());
        self.checking.clear();
        let xray = serde_json::json!({
            "engine": "xray", "name": "Xray", "based_on": "", "version": "1",
            "browser_version": "", "recommended": true, "source_url": "", "license": "",
            "download_size": 100, "installed_size": 100, "profiles": 0, "state": "downloading",
            "done": 40
        });
        self.programs = serde_json::from_value(xray).into_iter().collect();
        cx.emit(Changed);
        cx.notify();
    }

    /// Shows every state of a proxy there is, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend(&mut self, cx: &mut Context<Self>) {
        let mut cards = self.cards.to_vec();
        for (card, report) in cards.iter_mut().zip(sample()) {
            card.last_check = report.map(|report| CheckReport {
                checked_at: card.created_at,
                ..report
            });
        }
        self.cards = Rc::new(cards.into());
        self.checking = self
            .cards
            .iter()
            .skip(2)
            .take(1)
            .map(|card| card.id)
            .collect();
        self.places = GeoBaseState::Ready {
            month: "2026-12".to_owned(),
        };
        cx.emit(Changed);
        cx.notify();
    }
}

/// VPN servers of every kind with a subscription, for pictures.
#[cfg(feature = "test-support")]
fn servers() -> Vec<RouteCard> {
    use hp_domain::route::{Line, Listed, Protocol, Way, parse_line};

    let link = |link: &str| match parse_line(link, &Protocol::Unknown) {
        Line::Other(Listed { way, .. }) => Some(way),
        _ => None,
    };
    let id = "0c5a4c8e-2f6b-4d3a-9e1f-7a8b9c0d1e2f";
    let key = "jNXHt1yRo0vDuchQlIP6Z0ZvjT3KtzVI-T4E7RoLJS0";
    let ways = [
        (
            "Амстердам",
            link(&format!(
                "vless://{id}@198.51.100.20:443?security=reality&sni=www.example.com&pbk={key}"
            )),
        ),
        (
            "Варшава",
            link("hy2://a@pl.example.net:443?sni=cdn.example.net"),
        ),
        ("Рига", link("trojan://a@lv.example.net:443")),
        (
            "Tor",
            serde_json::from_str::<Way>(r#"{"kind":"tor","country":"DE","bridges":"own"}"#).ok(),
        ),
    ];
    // The same ones every time: the window remembers what it is about.
    let id = |number: usize| {
        format!("00000000-0000-4000-8000-00000000000{number}")
            .parse()
            .ok()
    };
    let card = |(number, (name, way)): (usize, (&str, Option<Way>))| {
        Some(RouteCard {
            id: id(number)?,
            name: hp_domain::profile::RouteName::new(name).ok()?,
            way: way?,
            password: hp_domain::route::PasswordState::Set,
            created_at: 0,
            updated_at: 0,
            subscription: None,
            is_gone: name == "Рига",
            profiles: 2,
            last_check: None,
        })
    };
    ways.into_iter().enumerate().filter_map(card).collect()
}

/// What the last checks of the proxies may have found.
#[cfg(feature = "test-support")]
fn sample() -> Vec<Option<CheckReport>> {
    let works = |country: &str, city: &str, zone: &str, latency: u32| {
        serde_json::json!({ "checked_at": 0, "exit": "known", "ip": "198.51.100.20",
            "latency_ms": latency, "datagrams": "yes", "place": { "country": country,
            "city": city, "time_zone": zone, "network": "Example Networks" } })
    };
    let fails = |problem: &str| {
        serde_json::json!({ "checked_at": 0, "exit": "unknown", "answers": 0, "datagrams": "no",
            "problem": { "hop": 0, "problem": problem } })
    };
    let reports = [
        serde_json::Value::Null,
        works("DE", "Berlin", "Europe/Berlin", 84),
        works("DE", "Berlin", "Europe/Berlin", 91),
        works("PL", "Warsaw", "Europe/Warsaw", 120),
        works("GB", "London", "Europe/London", 66),
        works("US", "New York", "America/New_York", 210),
        fails("rejected"),
        fails("server_silent"),
        works("PL", "Warsaw", "Europe/Warsaw", 230),
    ];
    let read = |report| match serde_json::from_value(report) {
        Ok(report) => report,
        Err(error) => {
            tracing::error!(%error, "a sample is broken");
            None
        }
    };
    reports.into_iter().map(read).collect()
}
