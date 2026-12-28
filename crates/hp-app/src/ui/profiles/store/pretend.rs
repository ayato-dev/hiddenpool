//! Made-up profiles in every state there is, for pictures and tests.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::Context;
use hp_domain::identity::Preset;
use hp_domain::profile::{EngineId, ProfileCard};
use hp_domain::session::{Cut, Hold, LaunchProblem, NewAddress, SessionState};
use hp_domain::{PresetId, ProfileId, RouteId};

use super::{Changed, Lists, ProfilesStore, Traffic};

impl ProfilesStore {
    /// As they are on screen.
    fn first_cards(&self) -> Vec<&ProfileCard> {
        let mut cards: Vec<_> = self.lists.profiles.iter().collect();
        cards.sort_by_key(|card| (!card.pinned, card.name.to_string()));
        cards
    }

    /// As it is on the first day, for pictures.
    pub fn pretend_nothing(&mut self, cx: &mut Context<Self>) {
        self.lists = Lists::default();
        cx.emit(Changed);
        cx.notify();
    }

    /// The first profile could not be opened because of this, for pictures and tests.
    pub fn pretend_failed(&mut self, problem: LaunchProblem, cx: &mut Context<Self>) {
        let first = self.lists.profiles.iter().map(|card| card.id).take(1);
        self.lists.sessions = Arc::new(first.zip([SessionState::Failed(problem)]).collect());
        cx.emit(Changed);
        cx.notify();
    }

    /// Three devices put aside, for pictures.
    pub fn pretend_presets(&mut self, cx: &mut Context<Self>) {
        use hp_domain::identity::{DeviceKind, DeviceParts, Gpu};
        use hp_domain::profile::PresetName;

        let preset = |(name, device, card, cores, memory): (&str, _, &str, _, _)| {
            Some(Preset {
                id: PresetId::new(),
                name: PresetName::new(name).ok()?,
                engine: EngineId::ALIASMODE,
                parts: DeviceParts {
                    device: Some(device),
                    gpu: Some(Gpu {
                        vendor: String::new(),
                        renderer: card.to_owned(),
                    }),
                    cores: Some(cores),
                    memory: Some(memory),
                    ..DeviceParts::default()
                },
            })
        };
        let presets = [
            (
                "Shop",
                DeviceKind::Windows,
                "NVIDIA GeForce RTX 4060",
                12,
                16,
            ),
            ("Ads", DeviceKind::Mac, "Apple M3", 8, 16),
            ("Phone", DeviceKind::Android, "Adreno (TM) 740", 8, 8),
        ];
        self.lists.presets = Arc::new(presets.into_iter().filter_map(preset).collect());
        cx.emit(Changed);
        cx.notify();
    }

    /// Two locked profiles, one whose password has been given, and one at work, for pictures.
    pub fn pretend_seals(&mut self, cx: &mut Context<Self>) {
        use hp_domain::profile::Seal;
        let mut profiles: Vec<_> = self.first_cards().into_iter().cloned().collect();
        for (card, is_locked) in profiles.iter_mut().zip([true, false, true, false]) {
            card.seal = Some(Seal {
                is_locked,
                size: 1_400_000_000,
                sealed_at: 0,
            });
            if is_locked {
                *card = card.concealed();
            }
        }
        let at_work = SessionState::Sealing {
            done: 42,
            whole: 100,
        };
        let sessions = profiles.iter().skip(3).map(|card| card.id).zip([at_work]);
        self.lists.sessions = Arc::new(sessions.collect());
        self.lists.profiles = Arc::new(profiles.into());
        cx.emit(Changed);
        cx.notify();
    }

    /// Shows every state of a profile there is, for pictures.
    pub fn pretend_sessions(&mut self, cx: &mut Context<Self>) {
        let question = sample_question();
        let states = [
            SessionState::Running { since: 0 },
            SessionState::Failed(LaunchProblem::NotInstalled),
            SessionState::AwaitsBrowser,
            SessionState::Failed(LaunchProblem::Geo(Box::new(question))),
            SessionState::Starting,
            SessionState::Queued,
            SessionState::Closing { stuck: true },
            SessionState::Failed(LaunchProblem::Crashed { code: 0xC000_0005 }),
            SessionState::Failed(LaunchProblem::Blocked),
        ];
        let cards = self.first_cards();
        let sessions = cards.iter().map(|card| card.id).zip(states);
        self.lists.sessions = Arc::new(sessions.collect());
        let traffic = Traffic {
            up: 1_900_000,
            down: 48_200_000,
        };
        let open = self
            .lists
            .sessions
            .iter()
            .filter(|(_, state)| **state == SessionState::Running { since: 0 });
        self.traffic = open.map(|(id, _)| (*id, traffic)).collect();
        cx.emit(Changed);
        cx.notify();
    }

    /// Names that no line has room for, for pictures.
    pub fn pretend_long_names(&mut self) {
        let mut profiles = self.lists.profiles.to_vec();
        for card in &mut profiles {
            let name = format!("{} wholesale account No 2", card.name);
            if let Ok(name) = hp_domain::profile::ProfileName::new(&name) {
                card.name = name;
            }
        }
        self.lists.profiles = Arc::new(profiles.into());
    }

    /// The proxy of some open profiles has broken off, and another profile goes on without its
    /// own, for pictures and tests. Tells which proxy it is.
    pub fn pretend_broken(&mut self, cx: &mut Context<Self>) -> Option<RouteId> {
        let why = hp_domain::session::CutReason::Proxy {
            hop: 0,
            problem: hp_domain::route::NetProblem::ServerSilent,
        };
        self.pretend_cut(why, cx)
    }

    /// The same for another reason.
    pub fn pretend_cut(
        &mut self,
        why: hp_domain::session::CutReason,
        cx: &mut Context<Self>,
    ) -> Option<RouteId> {
        let mut cards = self.first_cards();
        cards.retain(|card| card.route_id != RouteId::DIRECT);
        let route_id = cards.first()?.route_id;
        let ids: Vec<ProfileId> = cards.iter().map(|card| card.id).take(6).collect();
        let (broken, other) = ids.split_at(ids.len() - 1);
        let cut = Cut {
            since: 0,
            route_id,
            why,
        };
        let running = |id: &ProfileId| (*id, SessionState::Running { since: 0 });
        self.lists.sessions = Arc::new(ids.iter().map(running).collect());
        self.lists.cuts = Arc::new(broken.iter().map(|id| (*id, cut.clone())).collect());
        self.lists.ways = Arc::new(other.iter().map(|id| (*id, RouteId::DIRECT)).collect());
        cx.emit(Changed);
        cx.notify();
        Some(route_id)
    }

    /// The first of so many proxies show other addresses to so many open profiles, for pictures.
    /// Tells which proxies these are.
    pub fn pretend_new_addresses(
        &mut self,
        proxies: usize,
        profiles: usize,
        fits: bool,
        cx: &mut Context<Self>,
    ) -> Vec<RouteId> {
        use hp_domain::route::Place;
        use hp_domain::session::Address;
        let cards = self.first_cards();
        let mut route_ids: Vec<RouteId> = Vec::new();
        for card in &cards {
            if card.route_id != RouteId::DIRECT && !route_ids.contains(&card.route_id) {
                route_ids.push(card.route_id);
            }
        }
        route_ids.truncate(proxies);
        let address = |last| Address {
            ip: [198, 51, 100, last].into(),
            place: Some(Place {
                country: "DE".to_owned(),
                city: Some("Berlin".to_owned()),
                time_zone: Some("Europe/Berlin".to_owned()),
                point: None,
                network: None,
            }),
        };
        let new = |route_id| NewAddress {
            since: 0,
            route_id,
            was: address(5),
            now: address(24),
            fits,
        };
        let ids = cards.iter().map(|card| card.id).take(profiles);
        let ways = route_ids.iter().copied().cycle();
        let all: HashMap<_, _> = ids.zip(ways.map(new)).collect();
        let running = |id: &ProfileId| (*id, SessionState::Running { since: 0 });
        self.lists.sessions = Arc::new(all.keys().map(running).collect());
        self.lists.new_addresses = Arc::new(all);
        cx.emit(Changed);
        cx.notify();
        route_ids
    }

    /// An agent at work, and a profile handed over to the person, for pictures.
    pub fn pretend_agents(&mut self, cx: &mut Context<Self>) {
        let cards = self.first_cards();
        let holds = [
            Hold::Agent {
                name: "Claude Code".to_owned(),
            },
            Hold::Person {
                reason: Some("Пройдите, пожалуйста, капчу".to_owned()),
            },
            Hold::Person { reason: None },
        ];
        let ids: Vec<ProfileId> = cards.iter().map(|card| card.id).take(holds.len()).collect();
        let running = |id: &ProfileId| (*id, SessionState::Running { since: 0 });
        self.lists.sessions = Arc::new(ids.iter().map(running).collect());
        self.lists.holds = Arc::new(ids.into_iter().zip(holds).collect());
        cx.emit(Changed);
        cx.notify();
    }
}

/// A proxy in Berlin and a fingerprint of New York.
fn sample_question() -> hp_domain::session::GeoQuestion {
    use hp_domain::route::Place;
    use hp_domain::session::{Difference, GeoQuestion};
    let difference = |own: &str, wanted: &str| Difference {
        own: Some(own.to_owned()),
        wanted: wanted.to_owned(),
    };
    GeoQuestion {
        place: Some(Place {
            country: "DE".to_owned(),
            city: Some("Berlin".to_owned()),
            time_zone: Some("Europe/Berlin".to_owned()),
            point: None,
            network: None,
        }),
        time_zone: Some(difference("America/New_York", "Europe/Berlin")),
        language: Some(difference("en-US", "de-DE")),
    }
}
