//! Proxies as the core has them. Lives as long as the program.

use std::collections::{HashMap, HashSet};

use gpui_kit::{Context, EventEmitter};
use hp_domain::RouteId;
use hp_domain::command::routes::{RouteList, RouteListOutput};
use hp_domain::engine::{EngineState, EngineVersion};
use hp_domain::error::CommandError;
use hp_domain::geo::GeoBaseState;
#[cfg(feature = "test-support")]
use hp_domain::route::CheckReport;
use hp_domain::route::{Place, RouteCard};
use hp_domain::text::natural_key;

use crate::ui::core_link::{CoreLink, Turns};
use crate::ui::sounds::{self, Sound};

/// Whether the list can be shown.
pub enum Reading {
    First,
    Done,
    Failed(CommandError),
}

pub struct ProxiesStore {
    core: CoreLink,
    /// Without the direct way, by name as people count.
    cards: Vec<RouteCard>,
    /// Tells where this computer itself goes online from.
    direct: Option<RouteCard>,
    checking: HashSet<RouteId>,
    places: GeoBaseState,
    programs: Vec<EngineVersion>,
    passwords_readable: bool,
    reading: Reading,
    turns: Turns,
}

/// The proxies have changed.
pub struct Changed;

impl EventEmitter<Changed> for ProxiesStore {}

impl ProxiesStore {
    pub fn new(core: CoreLink, cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            core,
            cards: Vec::new(),
            direct: None,
            checking: HashSet::new(),
            places: GeoBaseState::Missing,
            programs: Vec::new(),
            passwords_readable: true,
            reading: Reading::First,
            turns: Turns::default(),
        };
        store.refresh(cx);
        store
    }

    pub fn cards(&self) -> &[RouteCard] {
        &self.cards
    }

    pub fn card(&self, id: RouteId) -> Option<&RouteCard> {
        self.cards.iter().find(|card| card.id == id)
    }

    /// Where a route was seen to go online from by the last check.
    pub fn place(&self, id: RouteId) -> Option<&Place> {
        let mut all = self.cards.iter().chain(&self.direct);
        let card = all.find(|card| card.id == id)?;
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
        &self.reading
    }

    /// Reads everything again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.turns.begin() {
            return;
        }
        let answer = self.core.call(RouteList {});
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            // The store lives as long as the program; there is nobody to tell after its end.
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(answer) => {
                        this.hear(&answer, cx);
                        this.take(answer);
                    }
                    Err(error) => {
                        tracing::error!(%error, "cannot read the proxies");
                        this.reading = Reading::Failed(error);
                    }
                }
                cx.emit(Changed);
                cx.notify();
                if this.turns.end() {
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn take(&mut self, answer: RouteListOutput) {
        let (direct, mut cards): (Vec<_>, Vec<_>) =
            answer.items.into_iter().partition(RouteCard::is_built_in);
        self.direct = direct.into_iter().next();
        cards.sort_by_cached_key(|card| natural_key(card.name.as_str()));
        self.cards = cards;
        self.checking = answer.checking.into_iter().collect();
        self.places = answer.places;
        self.programs = answer.programs;
        self.passwords_readable = answer.passwords_readable;
        self.reading = Reading::Done;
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

    /// Shows every state of a proxy there is, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend(&mut self, cx: &mut Context<Self>) {
        for (card, report) in self.cards.iter_mut().zip(sample()) {
            card.last_check = report.map(|report| CheckReport {
                checked_at: card.created_at,
                ..report
            });
        }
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
