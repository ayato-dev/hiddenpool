//! Profiles, groups, stages, tags and presets as the core has them. Lives as long as the program.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, Context, EventEmitter};
use hp_domain::command::fingerprints::PresetList;
use hp_domain::command::profiles::{GroupList, ProfileList, StageList, TagList, TagUse};
use hp_domain::command::sessions::SessionList;
use hp_domain::error::CommandError;
use hp_domain::identity::Preset;
use hp_domain::profile::{EngineId, Group, ProfileCard, Stage};
use hp_domain::session::{Cut, Hold, NetworkState, Session, SessionState};
use hp_domain::{GroupId, PresetId, ProfileId, RouteId, StageId};

use crate::ui::core_link::{CoreLink, Turns};
use crate::ui::sounds::{self, Sound};

/// Shared with the search, which runs away from the window.
#[derive(Debug, Clone, Default)]
pub struct Lists {
    pub profiles: Arc<Vec<ProfileCard>>,
    pub bin: Arc<Vec<ProfileCard>>,
    pub groups: Arc<Vec<Group>>,
    pub stages: Arc<Vec<Stage>>,
    pub tags: Vec<TagUse>,
    /// Devices the person has put aside.
    pub presets: Arc<Vec<Preset>>,
    /// Profiles that are not simply closed.
    pub sessions: Arc<HashMap<ProfileId, SessionState>>,
    pub networks: Arc<HashMap<ProfileId, NetworkState>>,
    /// Who works with the pages of the profiles agents can reach.
    pub holds: Arc<HashMap<ProfileId, Hold>>,
    /// Open profiles nothing goes out of: their proxy has broken off.
    pub cuts: Arc<HashMap<ProfileId, Cut>>,
    /// Those that go another way than their own until they close.
    pub other_ways: Arc<HashMap<ProfileId, RouteId>>,
}

impl Lists {
    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub fn stage(&self, id: StageId) -> Option<&Stage> {
        self.stages.iter().find(|stage| stage.id == id)
    }

    pub fn preset(&self, id: PresetId) -> Option<&Preset> {
        self.presets.iter().find(|preset| preset.id == id)
    }

    /// The presets for this browser.
    pub fn presets_for(&self, engine: &EngineId) -> impl Iterator<Item = &Preset> {
        self.presets
            .iter()
            .filter(move |preset| preset.engine == *engine)
    }

    /// What the profile is doing; nothing when it is simply closed.
    pub fn session(&self, id: ProfileId) -> Option<&SessionState> {
        self.sessions.get(&id)
    }

    /// How the network of an open profile is doing.
    pub fn network(&self, id: ProfileId) -> Option<&NetworkState> {
        self.networks.get(&id)
    }

    /// Browsers that run or are about to.
    pub fn open_count(&self) -> usize {
        let active = self.sessions.values().filter(|state| state.is_active());
        active.count()
    }

    /// Outside the bin.
    pub fn profile(&self, id: ProfileId) -> Option<&ProfileCard> {
        self.profiles.iter().find(|card| card.id == id)
    }
}

/// Whether [`ProfilesStore::lists`] can be shown.
pub enum Reading {
    First,
    Done,
    Failed(CommandError),
}

pub struct ProfilesStore {
    core: CoreLink,
    lists: Lists,
    reading: Reading,
    turns: Turns,
}

/// The lists have changed.
pub struct Changed;

/// These profiles did not open: the person has to say something about their place first.
pub struct Asked(pub Vec<ProfileId>);

impl EventEmitter<Changed> for ProfilesStore {}
impl EventEmitter<Asked> for ProfilesStore {}

impl ProfilesStore {
    pub fn new(core: CoreLink, cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            core,
            lists: Lists::default(),
            reading: Reading::First,
            turns: Turns::default(),
        };
        store.refresh(cx);
        store
    }

    pub fn lists(&self) -> &Lists {
        &self.lists
    }

    pub fn reading(&self) -> &Reading {
        &self.reading
    }

    /// Takes these cards in at once, before the next reading.
    pub fn learn(&mut self, cards: Vec<ProfileCard>, cx: &mut Context<Self>) {
        let mut profiles = self.lists.profiles.to_vec();
        for card in cards {
            if let Some(known) = profiles.iter_mut().find(|known| known.id == card.id) {
                *known = card;
            }
        }
        self.lists.profiles = Arc::new(profiles);
        cx.emit(Changed);
        cx.notify();
    }

    /// Reads everything again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.turns.begin() {
            return;
        }
        let core = self.core.clone();
        cx.spawn(async move |this, cx| {
            let lists = read(&core).await;
            // The store lives as long as the program; there is nobody to tell after its end.
            let _ = this.update(cx, |this, cx| {
                match lists {
                    Ok(lists) => {
                        this.hear(&lists.sessions, cx);
                        this.lists = lists;
                        this.reading = Reading::Done;
                    }
                    Err(error) => {
                        tracing::error!(%error, "cannot read the profiles");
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
}

impl ProfilesStore {
    /// As it is on the first day, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend_nothing(&mut self, cx: &mut Context<Self>) {
        self.lists = Lists::default();
        cx.emit(Changed);
        cx.notify();
    }

    /// The first profile could not be opened because of this, for pictures and tests.
    #[cfg(feature = "test-support")]
    pub fn pretend_failed(
        &mut self,
        problem: hp_domain::session::LaunchProblem,
        cx: &mut Context<Self>,
    ) {
        let first = self.lists.profiles.iter().map(|card| card.id).take(1);
        self.lists.sessions = Arc::new(first.zip([SessionState::Failed(problem)]).collect());
        cx.emit(Changed);
        cx.notify();
    }

    /// Three devices put aside, for pictures.
    #[cfg(feature = "test-support")]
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
    #[cfg(feature = "test-support")]
    pub fn pretend_seals(&mut self, cx: &mut Context<Self>) {
        use hp_domain::profile::Seal;
        let mut profiles = self.lists.profiles.to_vec();
        profiles.sort_by_key(|card| (!card.pinned, card.name.to_string()));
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
        self.lists.profiles = Arc::new(profiles);
        cx.emit(Changed);
        cx.notify();
    }

    /// Shows every state of a profile there is, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend_sessions(&mut self, cx: &mut Context<Self>) {
        use hp_domain::session::LaunchProblem;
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
        let mut cards: Vec<&ProfileCard> = self.lists.profiles.iter().collect();
        cards.sort_by_key(|card| (!card.pinned, card.name.to_string()));
        let sessions = cards.iter().map(|card| card.id).zip(states);
        self.lists.sessions = Arc::new(sessions.collect());
        let network = NetworkState {
            up: 1_900_000,
            down: 48_200_000,
            ..NetworkState::default()
        };
        let open = self
            .lists
            .sessions
            .iter()
            .filter(|(_, state)| **state == SessionState::Running { since: 0 });
        let networks = open.map(|(id, _)| (*id, network.clone())).collect();
        self.lists.networks = Arc::new(networks);
        cx.emit(Changed);
        cx.notify();
    }

    /// The proxy of some open profiles has broken off, and another profile goes on without its
    /// own, for pictures and tests. Tells which proxy it is.
    #[cfg(feature = "test-support")]
    pub fn pretend_broken(&mut self, cx: &mut Context<Self>) -> Option<RouteId> {
        use hp_domain::route::NetProblem;
        use hp_domain::session::CutReason;
        let mut cards: Vec<&ProfileCard> = self.lists.profiles.iter().collect();
        cards.sort_by_key(|card| (!card.pinned, card.name.to_string()));
        cards.retain(|card| card.route_id != RouteId::DIRECT);
        let route_id = cards.first()?.route_id;
        let ids: Vec<ProfileId> = cards.iter().map(|card| card.id).take(6).collect();
        let (broken, other) = ids.split_at(ids.len() - 1);
        let cut = Cut {
            since: 0,
            route_id,
            why: CutReason::Proxy {
                hop: 0,
                problem: NetProblem::ServerSilent,
            },
        };
        let running = |id: &ProfileId| (*id, SessionState::Running { since: 0 });
        self.lists.sessions = Arc::new(ids.iter().map(running).collect());
        self.lists.cuts = Arc::new(broken.iter().map(|id| (*id, cut.clone())).collect());
        self.lists.other_ways = Arc::new(other.iter().map(|id| (*id, RouteId::DIRECT)).collect());
        cx.emit(Changed);
        cx.notify();
        Some(route_id)
    }

    /// An agent at work, and a profile handed over to the person, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend_agents(&mut self, cx: &mut Context<Self>) {
        let mut cards: Vec<&ProfileCard> = self.lists.profiles.iter().collect();
        cards.sort_by_key(|card| (!card.pinned, card.name.to_string()));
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

    /// Reads only what the profiles are doing: that changes much more often than the rest.
    pub fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        let answer = self.core.call(SessionList {});
        cx.spawn(async move |this, cx| {
            let Doing {
                sessions,
                networks,
                holds,
                cuts,
                other_ways,
            } = match answer.await {
                Ok(sessions) => by_profile(sessions),
                Err(error) => {
                    tracing::error!(%error, "cannot read which profiles are open");
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.hear(&sessions, cx);
                let asked = this.newly_asked(&sessions);
                this.lists.sessions = sessions;
                this.lists.networks = networks;
                this.lists.holds = holds;
                this.lists.cuts = cuts;
                this.lists.other_ways = other_ways;
                if !asked.is_empty() {
                    cx.emit(Asked(asked));
                }
                cx.emit(Changed);
                cx.notify();
            });
        })
        .detach();
    }

    fn newly_asked(&self, new: &HashMap<ProfileId, SessionState>) -> Vec<ProfileId> {
        let is_asked = |state| super::gate::is_asked(state);
        let asked = new
            .iter()
            .filter(|(id, state)| is_asked(Some(*state)) && !is_asked(self.lists.sessions.get(id)));
        asked.map(|(id, _)| *id).collect()
    }

    /// Whoever waits for a profile may look elsewhere.
    fn hear(&self, new: &HashMap<ProfileId, SessionState>, cx: &mut App) {
        let waited = |id: &ProfileId| {
            let old = self.lists.sessions.get(id);
            old.is_some_and(SessionState::is_opening)
        };
        let mut ended = new.iter().filter(|(id, _)| waited(id));
        let sound = ended.find_map(|(_, state)| match state {
            SessionState::Running { .. } => Some(Sound::Done),
            SessionState::Failed(_) => Some(Sound::Failed),
            _ => None,
        });
        if let Some(sound) = sound {
            sounds::play(sound, cx);
        }
    }
}

type ByProfile<T> = Arc<HashMap<ProfileId, T>>;

/// What profiles that are not simply closed are doing.
struct Doing {
    sessions: ByProfile<SessionState>,
    networks: ByProfile<NetworkState>,
    holds: ByProfile<Hold>,
    cuts: ByProfile<Cut>,
    other_ways: ByProfile<RouteId>,
}

fn by_profile(all: Vec<Session>) -> Doing {
    let (mut sessions, mut networks) = (HashMap::new(), HashMap::new());
    let mut holds = HashMap::new();
    let (mut cuts, mut other_ways) = (HashMap::new(), HashMap::new());
    for session in all {
        let id = session.profile_id;
        if matches!(session.state, SessionState::Running { .. }) {
            networks.extend(session.network.map(|network| (id, network)));
            holds.extend(session.hold.map(|hold| (id, hold)));
            cuts.extend(session.cut.map(|cut| (id, cut)));
            other_ways.extend(session.other_way.map(|way| (id, way)));
        }
        sessions.insert(id, session.state);
    }
    Doing {
        sessions: Arc::new(sessions),
        networks: Arc::new(networks),
        holds: Arc::new(holds),
        cuts: Arc::new(cuts),
        other_ways: Arc::new(other_ways),
    }
}

async fn read(core: &CoreLink) -> Result<Lists, CommandError> {
    let list = |in_trash| {
        core.call(ProfileList {
            query: None,
            in_trash,
        })
    };
    // All of them run at once; only the waiting is one after another.
    let (profiles, bin) = (list(false), list(true));
    let groups = core.call(GroupList {});
    let stages = core.call(StageList {});
    let tags = core.call(TagList {});
    let presets = core.call(PresetList {});
    let sessions = core.call(SessionList {});
    let Doing {
        sessions,
        networks,
        holds,
        cuts,
        other_ways,
    } = by_profile(sessions.await?);
    Ok(Lists {
        profiles: Arc::new(profiles.await?.items),
        bin: Arc::new(bin.await?.items),
        groups: Arc::new(groups.await?),
        stages: Arc::new(stages.await?),
        tags: tags.await?,
        presets: Arc::new(presets.await?),
        sessions,
        networks,
        holds,
        cuts,
        other_ways,
    })
}

/// A proxy in Berlin and a fingerprint of New York.
#[cfg(feature = "test-support")]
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
