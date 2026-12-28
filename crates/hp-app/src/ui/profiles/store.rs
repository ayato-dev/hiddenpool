//! Profiles, groups, stages, tags and presets as the core has them. Lives as long as the program.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{App, Context, EventEmitter, SharedString, Task};
use hp_domain::command::fingerprints::PresetList;
use hp_domain::command::profiles::{
    GroupList, GroupUpdate, ProfileList, ProfilePatch, ProfileUpdate, StageList, StageUpdate,
    TagList, TagUse,
};
use hp_domain::command::sessions::SessionList;
use hp_domain::command::{Command, Request};
use hp_domain::error::CommandError;
use hp_domain::identity::Preset;
use hp_domain::profile::{EngineId, Group, LabelColor, ProfileCard, ProfileKind, RunState, Stage};
use hp_domain::session::{
    Cut, Hold, LaunchProblem, NetworkState, NewAddress, Session, SessionState,
};
use hp_domain::{GroupId, PresetId, ProfileId, RouteId, StageId};

use super::undo::{self, Undo};
use crate::ui::core_link::CoreLink;
use crate::ui::exchange::{self, Reading, Reads};
use crate::ui::sounds::{self, Sound};

/// Profiles, with what is asked of them for every row and every frame.
#[derive(Debug, Default)]
pub struct Cards {
    all: Vec<ProfileCard>,
    places: HashMap<ProfileId, usize>,
    /// How many each group has, and how many have none.
    in_groups: HashMap<Option<GroupId>, usize>,
    has_unlocked: bool,
}

impl From<Vec<ProfileCard>> for Cards {
    fn from(all: Vec<ProfileCard>) -> Self {
        let places = all.iter().enumerate();
        let places = places.map(|(ix, card)| (card.id, ix)).collect();
        let mut in_groups = HashMap::new();
        for card in &all {
            *in_groups.entry(card.group_id).or_default() += 1;
        }
        let is_unlocked = |card: &ProfileCard| card.seal.is_some() && !card.is_locked();
        Self {
            has_unlocked: all.iter().any(is_unlocked),
            all,
            places,
            in_groups,
        }
    }
}

impl Deref for Cards {
    type Target = [ProfileCard];

    fn deref(&self) -> &Self::Target {
        &self.all
    }
}

impl Cards {
    pub fn card(&self, id: ProfileId) -> Option<&ProfileCard> {
        self.all.get(*self.places.get(&id)?)
    }

    /// `None` is for those without a group.
    pub fn count_in(&self, group: Option<GroupId>) -> usize {
        self.in_groups.get(&group).copied().unwrap_or(0)
    }

    /// Whether there is one with a password that has been given.
    pub fn has_unlocked(&self) -> bool {
        self.has_unlocked
    }
}

/// Bytes that have gone through the network of an open profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Traffic {
    pub up: u64,
    pub down: u64,
}

/// A group or a stage.
pub struct Label<I> {
    pub id: I,
    pub name: SharedString,
    pub color: LabelColor,
}

/// Shared with the search, which runs away from the window.
#[derive(Debug, Clone, Default)]
pub struct Lists {
    pub profiles: Arc<Cards>,
    pub bin: Arc<Cards>,
    pub groups: Arc<Vec<Group>>,
    pub stages: Arc<Vec<Stage>>,
    pub tags: Vec<TagUse>,
    /// Devices the person has put aside.
    pub presets: Arc<Vec<Preset>>,
    /// Profiles that are not simply closed.
    pub sessions: Arc<HashMap<ProfileId, SessionState>>,
    /// Without the bytes, which are nothing for a list: [`ProfilesStore::traffic`].
    pub networks: Arc<HashMap<ProfileId, NetworkState>>,
    /// Who works with the pages of the profiles agents can reach.
    pub holds: Arc<HashMap<ProfileId, Hold>>,
    /// Open profiles nothing goes out of: their proxy has broken off.
    pub cuts: Arc<HashMap<ProfileId, Cut>>,
    /// Open profiles whose proxy shows another address than at their start.
    pub new_addresses: Arc<HashMap<ProfileId, NewAddress>>,
    /// The ways open profiles go.
    pub ways: Arc<HashMap<ProfileId, RouteId>>,
}

impl Lists {
    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub fn stage(&self, id: StageId) -> Option<&Stage> {
        self.stages.iter().find(|stage| stage.id == id)
    }

    pub fn group_labels(&self) -> Vec<Label<GroupId>> {
        let groups = self.groups.iter().map(|group| Label {
            id: group.id,
            name: group.name.to_string().into(),
            color: group.color,
        });
        groups.collect()
    }

    pub fn stage_labels(&self) -> Vec<Label<StageId>> {
        let stages = self.stages.iter().map(|stage| Label {
            id: stage.id,
            name: stage.name.to_string().into(),
            color: stage.color,
        });
        stages.collect()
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

    /// Profiles with a password whose data could not be encrypted.
    pub fn unsealed_count(&self) -> usize {
        let sessions = self.sessions.iter().filter(|(id, state)| {
            let has_password = self.profile(**id).is_some_and(|card| card.seal.is_some());
            has_password && matches!(state, SessionState::Failed(LaunchProblem::NotSealed(_)))
        });
        sessions.count()
    }

    /// Whether the end of the browsers is the end of something they keep.
    pub fn is_disposable_open(&self) -> bool {
        self.profiles.iter().any(|card| {
            let session = self.session(card.id);
            card.kind == ProfileKind::Disposable && session.is_some_and(SessionState::is_active)
        })
    }

    /// The way an open profile goes online, which until it closes may be another than its own.
    pub fn way_of(&self, id: ProfileId) -> Option<RouteId> {
        let way = self.ways.get(&id).copied();
        way.or_else(|| Some(self.profile(id)?.route_id))
    }

    /// Outside the bin.
    pub fn profile(&self, id: ProfileId) -> Option<&ProfileCard> {
        self.profiles.card(id)
    }

    fn doing(&self) -> Doing {
        Doing {
            sessions: Arc::clone(&self.sessions),
            networks: Arc::clone(&self.networks),
            holds: Arc::clone(&self.holds),
            cuts: Arc::clone(&self.cuts),
            new_addresses: Arc::clone(&self.new_addresses),
            ways: Arc::clone(&self.ways),
        }
    }

    /// The same lists with what the profiles are doing now.
    fn with(self, doing: Doing) -> Self {
        let Doing {
            sessions,
            networks,
            holds,
            cuts,
            new_addresses,
            ways,
        } = doing;
        Self {
            sessions,
            networks,
            holds,
            cuts,
            new_addresses,
            ways,
            ..self
        }
    }
}

pub struct ProfilesStore {
    core: CoreLink,
    lists: Lists,
    traffic: HashMap<ProfileId, Traffic>,
    reads: Reads,
    /// What the profiles are doing is read by itself.
    session_reads: Reads,
    /// The way back from the last change, and when it was made.
    last_change: Option<(Undo, Instant)>,
}

/// The lists have changed, or a profile has opened or closed. Whoever shows more than that of a
/// profile at work observes the store.
pub struct Changed;

/// The traffic has gone on. Nobody else hears of that: it changes every second, and only the
/// window of a profile shows it.
pub struct Flowed;

/// These profiles did not open: the person has to say something first.
pub struct Asked(pub Vec<ProfileId>);

impl EventEmitter<Changed> for ProfilesStore {}
impl EventEmitter<Flowed> for ProfilesStore {}
impl EventEmitter<Asked> for ProfilesStore {}

impl ProfilesStore {
    pub fn new(core: CoreLink, cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            core,
            lists: Lists::default(),
            traffic: HashMap::new(),
            reads: Reads::of("profiles"),
            session_reads: Reads::of("sessions"),
            last_change: None,
        };
        store.refresh(cx);
        store
    }

    pub fn lists(&self) -> &Lists {
        &self.lists
    }

    /// What has gone through the network of an open profile since it was opened.
    pub fn traffic(&self, id: ProfileId) -> Option<Traffic> {
        self.traffic.get(&id).copied()
    }

    pub fn reading(&self) -> &Reading {
        self.reads.reading()
    }

    /// Takes in cards the core has just answered with, before the next reading: a window about
    /// a new profile opens at once.
    pub fn learn(&mut self, cards: Vec<ProfileCard>, cx: &mut Context<Self>) {
        let mut profiles = self.lists.profiles.to_vec();
        for card in cards {
            match self.lists.profiles.places.get(&card.id) {
                Some(&ix) => profiles[ix] = card,
                None => profiles.push(card),
            }
        }
        self.lists.profiles = Arc::new(profiles.into());
        self.reads.learn();
        cx.emit(Changed);
        cx.notify();
    }

    /// From now on the keys take this back.
    pub fn keep(&mut self, undo: Undo, cx: &App) {
        self.last_change = Some((undo, cx.background_executor().now()));
    }

    /// What has just been changed cannot be taken back, and the keys are for nothing before it.
    pub fn keep_nothing(&mut self) {
        self.last_change = None;
    }

    /// Takes the last change back if the person still has it in mind.
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let last = self.last_change.take();
        if let Some((undo, _)) = last.filter(|(_, at)| now - *at < undo::IN_MIND) {
            undo.run(cx);
        }
    }

    /// Changes one profile. The pages show it as soon as the core has agreed, and the keys take it
    /// back.
    pub fn change(
        &self,
        profile_id: ProfileId,
        patch: ProfilePatch,
        cx: &Context<Self>,
    ) -> Task<Result<(), CommandError>> {
        let before = self.lists.profile(profile_id).cloned();
        let undo = Undo::revert(before.into_iter().collect(), undo::touched_by(&patch));
        let answer = self.core.call(ProfileUpdate { profile_id, patch });
        cx.spawn(async move |this, cx| {
            let card = answer.await?;
            let _ = this.update(cx, |this, cx| {
                this.keep(undo, cx);
                this.learn(vec![card], cx);
            });
            Ok(())
        })
    }

    /// The same with a group. It cannot be taken back.
    pub fn change_group(
        &self,
        request: GroupUpdate,
        cx: &Context<Self>,
    ) -> Task<Result<(), CommandError>> {
        let is_same = |one: &Group, other: &Group| one.id == other.id;
        self.change_label(request, |lists| &mut lists.groups, is_same, cx)
    }

    /// The same with a stage.
    pub fn change_stage(
        &self,
        request: StageUpdate,
        cx: &Context<Self>,
    ) -> Task<Result<(), CommandError>> {
        let is_same = |one: &Stage, other: &Stage| one.id == other.id;
        self.change_label(request, |lists| &mut lists.stages, is_same, cx)
    }

    fn change_label<R>(
        &self,
        request: R,
        list: fn(&mut Lists) -> &mut Arc<Vec<R::Output>>,
        is_same: fn(&R::Output, &R::Output) -> bool,
        cx: &Context<Self>,
    ) -> Task<Result<(), CommandError>>
    where
        R: Request<Output: Clone> + Into<Command>,
    {
        let answer = self.core.call(request);
        cx.spawn(async move |this, cx| {
            let label = answer.await?;
            let _ = this.update(cx, |this, cx| {
                let labels = Arc::make_mut(list(&mut this.lists));
                if let Some(known) = labels.iter_mut().find(|known| is_same(known, &label)) {
                    *known = label;
                }
                this.keep_nothing();
                this.reads.learn();
                cx.emit(Changed);
                cx.notify();
            });
            Ok(())
        })
    }

    /// Reads everything again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_sessions(cx);
        exchange::read(
            self,
            |this| &mut this.reads,
            |this, _| read(this.core.clone()),
            |this, lists, cx| {
                if let Some(lists) = lists {
                    this.lists = lists.with(this.lists.doing());
                }
                cx.emit(Changed);
                cx.notify();
            },
            Self::refresh,
            cx,
        );
    }

    /// Reads only what the profiles are doing: that changes much more often than the rest.
    pub fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        exchange::read(
            self,
            |this| &mut this.session_reads,
            |this, _| this.core.call(SessionList {}),
            |this, sessions, cx| {
                if let Some(sessions) = sessions {
                    this.take_sessions(sessions, cx);
                }
            },
            Self::refresh_sessions,
            cx,
        );
    }

    /// Takes in how these profiles are, as the core has just answered. A profile that waits for a
    /// word of the person and is opened once more is heard of again when it has to wait again.
    pub fn learn_sessions(&mut self, sessions: Vec<Session>, cx: &mut Context<Self>) {
        let mut doing = self.lists.doing();
        let states = sessions.into_iter();
        let states = states.map(|session| (session.profile_id, session.state));
        Arc::make_mut(&mut doing.sessions).extend(states);
        self.session_reads.learn();
        self.take(doing, cx);
        // What has been read meanwhile may be newer.
        self.refresh_sessions(cx);
    }

    pub(super) fn take_sessions(&mut self, sessions: Vec<Session>, cx: &mut Context<Self>) {
        let (doing, traffic) = by_profile(sessions);
        self.take(doing, cx);
        if self.traffic != traffic {
            self.traffic = traffic;
            cx.emit(Flowed);
        }
    }

    fn take(&mut self, doing: Doing, cx: &mut Context<Self>) {
        let before = self.lists.doing();
        if doing == before {
            return;
        }
        // How far the work with the data of a profile is changes many times a second, and no list
        // with it.
        if doing.run_states() != before.run_states() {
            cx.emit(Changed);
        }
        self.hear(&doing.sessions, cx);
        let asked = self.newly_asked(&doing.sessions);
        if !asked.is_empty() {
            cx.emit(Asked(asked));
        }
        self.lists = std::mem::take(&mut self.lists).with(doing);
        cx.notify();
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
    pub fn pretend_failed(&mut self, problem: LaunchProblem, cx: &mut Context<Self>) {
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
        self.lists.profiles = Arc::new(profiles.into());
        cx.emit(Changed);
        cx.notify();
    }

    /// Shows every state of a profile there is, for pictures.
    #[cfg(feature = "test-support")]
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
        let mut cards: Vec<&ProfileCard> = self.lists.profiles.iter().collect();
        cards.sort_by_key(|card| (!card.pinned, card.name.to_string()));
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
    #[cfg(feature = "test-support")]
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
    #[cfg(feature = "test-support")]
    pub fn pretend_broken(&mut self, cx: &mut Context<Self>) -> Option<RouteId> {
        let why = hp_domain::session::CutReason::Proxy {
            hop: 0,
            problem: hp_domain::route::NetProblem::ServerSilent,
        };
        self.pretend_cut(why, cx)
    }

    /// The same for another reason.
    #[cfg(feature = "test-support")]
    pub fn pretend_cut(
        &mut self,
        why: hp_domain::session::CutReason,
        cx: &mut Context<Self>,
    ) -> Option<RouteId> {
        let mut cards: Vec<&ProfileCard> = self.lists.profiles.iter().collect();
        cards.sort_by_key(|card| (!card.pinned, card.name.to_string()));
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
    #[cfg(feature = "test-support")]
    pub fn pretend_new_addresses(
        &mut self,
        proxies: usize,
        profiles: usize,
        fits: bool,
        cx: &mut Context<Self>,
    ) -> Vec<RouteId> {
        use hp_domain::route::Place;
        use hp_domain::session::Address;
        let mut cards: Vec<&ProfileCard> = self.lists.profiles.iter().collect();
        cards.sort_by_key(|card| (!card.pinned, card.name.to_string()));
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
#[derive(PartialEq)]
struct Doing {
    sessions: ByProfile<SessionState>,
    networks: ByProfile<NetworkState>,
    holds: ByProfile<Hold>,
    cuts: ByProfile<Cut>,
    new_addresses: ByProfile<NewAddress>,
    ways: ByProfile<RouteId>,
}

impl Doing {
    /// All that is searched and sorted by.
    fn run_states(&self) -> HashMap<ProfileId, RunState> {
        let sessions = self.sessions.iter();
        sessions
            .map(|(id, state)| (*id, state.run_state()))
            .collect()
    }
}

fn by_profile(all: Vec<Session>) -> (Doing, HashMap<ProfileId, Traffic>) {
    let (mut sessions, mut networks) = (HashMap::new(), HashMap::new());
    let mut traffic = HashMap::new();
    let mut holds = HashMap::new();
    let (mut cuts, mut ways) = (HashMap::new(), HashMap::new());
    let mut new_addresses = HashMap::new();
    for session in all {
        let id = session.profile_id;
        if matches!(session.state, SessionState::Running { .. }) {
            if let Some(mut network) = session.network {
                let bytes = Traffic {
                    up: std::mem::take(&mut network.up),
                    down: std::mem::take(&mut network.down),
                };
                traffic.insert(id, bytes);
                networks.insert(id, network);
            }
            holds.extend(session.hold.map(|hold| (id, hold)));
            cuts.extend(session.cut.map(|cut| (id, cut)));
            new_addresses.extend(session.new_address.map(|new| (id, new)));
            ways.extend(session.route_id.map(|way| (id, way)));
        }
        sessions.insert(id, session.state);
    }
    let doing = Doing {
        sessions: Arc::new(sessions),
        networks: Arc::new(networks),
        holds: Arc::new(holds),
        cuts: Arc::new(cuts),
        new_addresses: Arc::new(new_addresses),
        ways: Arc::new(ways),
    };
    (doing, traffic)
}

async fn read(core: CoreLink) -> Result<Lists, CommandError> {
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
    Ok(Lists {
        profiles: Arc::new(profiles.await?.items.into()),
        bin: Arc::new(bin.await?.items.into()),
        groups: Arc::new(groups.await?),
        stages: Arc::new(stages.await?),
        tags: tags.await?,
        presets: Arc::new(presets.await?),
        ..Lists::default()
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
