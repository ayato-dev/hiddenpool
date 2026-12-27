//! Open profiles (01 §5): starting their browsers a few at a time, following them to their
//! end and finding them again after a crash of HiddenPool.

mod browser;
mod check;
mod cookies;
mod gate;
mod guard;
mod held;
mod needed;
mod ready;
mod sealed;

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::FutureExt as _;
use futures::future::FusedFuture as _;
use hp_automation::{DriveError, Driver, Language};
use hp_domain::command::fingerprints::Checking;
use hp_domain::command::sessions::{ProfileLaunch, ProfileReroute};
use hp_domain::command::{Ack, Caller};
use hp_domain::event::CoreEvent;
use hp_domain::identity::Machine;
use hp_domain::profile::{LaunchMode, ProfileKind};
use hp_domain::session::{
    Cut, Hold, LaunchProblem, OnMismatch, SealProblem, Session, SessionState,
};
use hp_domain::settings::DirectPolicy;
use hp_domain::{AgentId, Clock, ProfileId, RouteId};
use hp_engines::Hands;
use hp_platform::process::{Process, SpawnError, spawn, spawn_with_channel};
use hp_store::Store;
use tokio::sync::{OnceCell, Semaphore, broadcast, oneshot};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::checks::ChecksService;
use crate::engines::EnginesService;
use crate::error::CoreError;
use crate::extensions::ExtensionsService;
use crate::network::{Entrance, NetworkService, Watch};
use crate::pages::{Pages, PagesError, Task, Worker};
use crate::places::Places;
use crate::profiles::{ProfileFolders, ProfilesService};
use crate::run_state::{SessionRecord, StateFile};
use crate::seal::SealService;
use crate::settings::SettingsService;
use browser::{Browser, LOOK_EVERY};
pub(crate) use cookies::{CookieWork, CookiesDone};
pub(crate) use guard::Seen;
use held::Place;
use ready::{Prepared, Ready};
pub(crate) use sealed::judge;

/// A browser that has not closed after this long is probably asking the person something.
const CLOSES_IN: Duration = Duration::from_secs(10);
/// The last words of a browser may come after its end.
const LAST_WORDS_IN: Duration = Duration::from_secs(1);
/// Clients of agents break a call off after a minute.
const LONGEST_WAIT_S: u16 = 60;
/// The first start of a browser reads fonts and builds caches.
const SPEAKS_IN: Duration = Duration::from_secs(90);
/// `STATUS_INVALID_IMAGE_HASH`: Windows does not trust a file of the browser.
const UNTRUSTED: u32 = 0xC000_0428;

/// What a browser is opened for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Purpose {
    #[default]
    Work,
    /// Only the fingerprint is looked at: nothing of the profile changes, and it may be open.
    Check,
    /// Only the cookies change. No site is visited, so nobody can see anything of the profile.
    Cookies,
}

impl Purpose {
    /// Whether sites are going to see the profile.
    fn is_seen(self) -> bool {
        self == Self::Work
    }

    /// Whether the browser works with the data of the profile.
    fn has_data(self) -> bool {
        self != Self::Check
    }
}

/// What a person wants from an open profile.
#[allow(
    clippy::struct_excessive_bools,
    reason = "five wishes that have nothing to do with each other"
)]
#[derive(Debug, Clone, Default)]
struct Wishes {
    close: CancellationToken,
    /// Without waiting for the browser.
    force: CancellationToken,
    on_mismatch: OnMismatch,
    on_computer_change: OnMismatch,
    allow_direct: bool,
    remove_foreign: bool,
    purpose: Purpose,
    /// Do not fail while the browser is on its way.
    awaits_browser: bool,
    /// `None`: as the profile says.
    launch_mode: Option<LaunchMode>,
    /// The way until the browser closes. `None`: that of the profile.
    way: Option<RouteId>,
    /// It has been open a moment ago, and the person goes on with the same pages.
    goes_on: bool,
    /// A person has opened or taken it, and has not given it to agents since.
    is_of_person: bool,
    /// Who had its pages before it closed to open again.
    hold: Option<Hold>,
}

impl Wishes {
    /// Whether they are the answer to what an earlier start has asked. About a start without a
    /// proxy the window asks before every start of the person, so that is no answer to an agent.
    fn answers(&self, before: &SessionState) -> bool {
        let SessionState::Failed(problem) = before else {
            return false;
        };
        match problem {
            LaunchProblem::Geo(_) => self.on_mismatch != OnMismatch::Ask,
            LaunchProblem::Computer { .. } => self.on_computer_change != OnMismatch::Ask,
            LaunchProblem::ForeignExtensions { .. } => self.remove_foreign,
            _ => false,
        }
    }
}

struct Entry {
    state: SessionState,
    wishes: Wishes,
    record: Option<SessionRecord>,
    network: Option<Watch>,
    /// For agents, when it was opened for them.
    pages: Option<Arc<Pages>>,
    /// Keeps the screen of a phone in every tab. Agents have nothing to do with it.
    dresser: Option<Arc<Pages>>,
    /// Nothing goes out of it now.
    cut: Option<Cut>,
    other_way: Option<RouteId>,
    /// It closes only to open again like this.
    next: Option<Wishes>,
}

impl Entry {
    fn new(state: SessionState, wishes: Wishes) -> Self {
        Self {
            state,
            other_way: wishes.way,
            wishes,
            record: None,
            network: None,
            pages: None,
            dresser: None,
            cut: None,
            next: None,
        }
    }
}

type Entries = HashMap<ProfileId, Entry>;

fn is_active(entries: &Entries, id: ProfileId) -> bool {
    entries.get(&id).is_some_and(|it| it.state.is_active())
}

/// What the service works with.
pub(crate) struct Parts {
    pub store: Store,
    pub clock: Arc<dyn Clock>,
    pub settings: SettingsService,
    pub profiles: ProfilesService,
    pub folders: ProfileFolders,
    pub engines: EnginesService,
    pub extensions: ExtensionsService,
    pub seals: SealService,
    pub network: NetworkService,
    pub checks: ChecksService,
    pub places: Places,
    pub state: Arc<StateFile>,
    pub events: broadcast::Sender<CoreEvent>,
    /// Browsers work without windows: for tests.
    pub are_unseen: bool,
}

struct Inner {
    parts: Parts,
    slots: OnceCell<Semaphore>,
    entries: Mutex<Entries>,
    checking: Mutex<HashMap<ProfileId, Checking>>,
    /// Checks of fingerprints go one after another.
    turn: tokio::sync::Mutex<()>,
    /// The program ends, and no profile opens any more.
    is_ending: AtomicBool,
}

/// A cheap handle; clones share one state.
#[derive(Clone)]
pub(crate) struct SessionsService {
    inner: Arc<Inner>,
}

impl SessionsService {
    pub fn new(parts: Parts) -> Self {
        Self {
            inner: Arc::new(Inner {
                parts,
                slots: OnceCell::new(),
                entries: Mutex::new(HashMap::new()),
                checking: Mutex::default(),
                turn: tokio::sync::Mutex::default(),
                is_ending: AtomicBool::new(false),
            }),
        }
    }

    pub fn list(&self) -> Vec<Session> {
        self.entries()
            .iter()
            .map(|(id, entry)| Session {
                profile_id: *id,
                state: entry.state.clone(),
                network: entry.network.as_ref().map(Watch::state),
                cut: entry.cut.clone(),
                other_way: entry.other_way,
                hold: entry.pages.as_deref().map(Pages::hold),
            })
            .collect()
    }

    /// Tells how the profiles are after `wait_s`, or at once. The person in the window sees how
    /// far a browser is and waits for it; everybody else is told at once that it is not there.
    pub async fn launch(
        &self,
        request: ProfileLaunch,
        caller: &Caller,
    ) -> Result<Vec<Session>, CoreError> {
        let ProfileLaunch {
            profile_ids: ids,
            on_geo_mismatch,
            on_computer_change,
            remove_foreign,
            allow_direct,
            launch_mode,
            wait_s,
        } = request;
        // Held first: what is true of the cards now has to be true when their browsers start.
        let mut held = self.hold(&ids, &SessionState::Queued);
        // Looked at only now: whatever was held before the program began to end is waited for.
        if self.inner.is_ending.load(Ordering::Relaxed) {
            return Err(CoreError::AtWork);
        }
        for id in &ids {
            // A profile that is not there or in the bin is refused before anything starts.
            let card = self.inner.parts.store.profiles().get(*id).await?;
            if card.deleted_at.is_some() {
                return Err(hp_store::StoreError::ProfileInTrash(*id).into());
            }
            if card.is_locked() {
                return Err(hp_store::StoreError::Locked(*id).into());
            }
        }
        for id in &ids {
            // The others are open already.
            let Some(Place { close, before }) = held.pass(*id) else {
                continue;
            };
            let mut wishes = Wishes {
                close,
                on_mismatch: on_geo_mismatch,
                on_computer_change,
                remove_foreign,
                allow_direct,
                launch_mode,
                awaits_browser: *caller == Caller::Ui,
                is_of_person: !matches!(caller, Caller::Mcp { .. }),
                ..Wishes::default()
            };
            // A person has answered the question an agent has run into: it opens for both of them.
            if let Some(before) = before.filter(|before| wishes.answers(&before.state)) {
                wishes.launch_mode = launch_mode.or(before.wishes.launch_mode);
            }
            self.begin(&mut self.entries(), *id, wishes);
        }
        self.tell();
        if let Some(wait_s) = wait_s {
            let patience = Duration::from_secs(wait_s.min(LONGEST_WAIT_S).into());
            let opening = self.wait_while(&ids, SessionState::is_opening);
            // Whoever waits hears how far they are, whatever that is.
            let _ = tokio::time::timeout(patience, opening).await;
        }
        let mut sessions = self.list();
        sessions.retain(|session| ids.contains(&session.profile_id));
        Ok(sessions)
    }

    /// Open profiles close and open again with their pages, by another way.
    pub async fn reroute(&self, request: ProfileReroute) -> Result<Ack, CoreError> {
        let ProfileReroute {
            profile_ids: ids,
            route_id,
            only_now,
        } = request;
        let parts = &self.inner.parts;
        if route_id == RouteId::DIRECT
            && parts.settings.view().await.db.launch_direct_policy == DirectPolicy::Deny
        {
            return Err(CoreError::Invalid {
                field: "route_id",
                reason: "direct_forbidden",
            });
        }
        // The browser that is open has something to lose, so a way that is no better is refused.
        let report = parts.checks.for_launch(route_id, Uuid::new_v4()).await;
        if route_id != RouteId::DIRECT && !report.is_ok_and(|report| report.works()) {
            return Err(CoreError::Invalid {
                field: "route_id",
                reason: "way_broken",
            });
        }
        if !only_now {
            let rows = parts.store.profiles();
            rows.assign_routes(ids.clone(), vec![route_id]).await?;
        }
        {
            let mut entries = self.entries();
            for id in &ids {
                let Some(entry) = entries.get_mut(id) else {
                    continue;
                };
                if !matches!(entry.state, SessionState::Running { .. }) {
                    continue;
                }
                entry.next = Some(Wishes {
                    // The person has chosen the place.
                    on_mismatch: OnMismatch::Fit,
                    allow_direct: true,
                    launch_mode: entry.wishes.launch_mode,
                    way: only_now.then_some(route_id),
                    goes_on: true,
                    is_of_person: entry.wishes.is_of_person,
                    hold: entry.pages.as_deref().map(Pages::hold),
                    ..Wishes::default()
                });
                entry.wishes.close.cancel();
            }
        }
        self.tell();
        Ok(Ack {})
    }

    /// The pages of an open profile, for whoever sends a command to them.
    pub fn pages(
        &self,
        id: ProfileId,
        caller: &Caller,
    ) -> Result<Task<impl Fn() + Clone + Send + 'static>, PagesError> {
        let pages = {
            let entries = self.entries();
            let entry = entries.get(&id).ok_or(PagesError::NotOpen)?;
            match (&entry.state, &entry.pages) {
                (SessionState::Running { .. }, Some(pages)) => Arc::clone(pages),
                (SessionState::Running { .. }, None) => return Err(PagesError::NotManaged),
                (SessionState::Failed(_), _) => return Err(PagesError::NotOpen),
                _ => return Err(PagesError::NotYet),
            }
        };
        let this = self.clone();
        Ok(Task {
            pages,
            worker: Worker::of(caller),
            changed: move || this.tell(),
        })
    }

    /// The person has opened one of these for themselves, or has taken it from an agent.
    pub fn with_person(&self, ids: &[ProfileId]) -> bool {
        let entries = self.entries();
        ids.iter().filter_map(|id| entries.get(id)).any(|entry| {
            let is_open = matches!(entry.state, SessionState::Running { .. });
            let hold = entry.pages.as_deref().map(Pages::hold);
            let is_held = matches!(hold, None | Some(Hold::Person { .. }));
            is_open && (is_held || entry.wishes.is_of_person)
        })
    }

    /// Whether one of these would open now and go straight to the network, with nobody asked
    /// about it.
    pub async fn goes_direct(&self, ids: &[ProfileId], purpose: Purpose) -> bool {
        let parts = &self.inner.parts;
        let wishes = Wishes {
            purpose,
            ..Wishes::default()
        };
        for id in ids {
            let is_open = is_active(&self.entries(), *id);
            let card = parts.store.profiles().get(*id).await;
            // Whatever is wrong with it is told when it is to open.
            if let Ok(card) = card
                && !is_open
                && card.route_id == RouteId::DIRECT
                && parts.may_open(&card, &wishes).await.is_ok()
            {
                return true;
            }
        }
        false
    }

    /// The person takes a profile from agents or gives it back.
    pub fn take_pages(&self, id: ProfileId, is_taken: bool) -> Result<Ack, PagesError> {
        let task = self.pages(id, &Caller::Ui)?;
        if is_taken {
            task.pages.take(None);
        } else {
            task.pages.give_back();
        }
        if let Some(entry) = self.entries().get_mut(&id) {
            entry.wishes.is_of_person = is_taken;
        }
        self.tell();
        Ok(Ack {})
    }

    /// An agent, or all of them, may not work any more. Its browsers stay as they are.
    pub fn dismiss_agents(&self, agent: Option<AgentId>) {
        let pages: Vec<_> = self
            .entries()
            .values()
            .filter_map(|entry| entry.pages.clone())
            .collect();
        for pages in pages {
            pages.dismiss(agent);
        }
        self.tell();
    }

    pub fn stop(&self, ids: &[ProfileId], force: bool) {
        let mut entries = self.entries();
        for id in ids {
            let Some(entry) = entries.get_mut(id) else {
                continue;
            };
            if !entry.state.is_active() {
                entries.remove(id);
                continue;
            }
            entry.next = None;
            entry.wishes.close.cancel();
            if force {
                entry.wishes.force.cancel();
            }
        }
        drop(entries);
        self.tell();
    }

    /// Refuses when a browser works with one of the profiles.
    pub fn make_sure_closed(&self, ids: &[ProfileId]) -> Result<(), CoreError> {
        let entries = self.entries();
        if ids.iter().any(|id| is_active(&entries, *id)) {
            return Err(CoreError::ProfileRunning);
        }
        Ok(())
    }

    /// Before the program ends: closes every browser, or leaves them to the next start. Those
    /// with a password are always closed and sealed, however long that takes.
    pub async fn wind_up(&self) {
        self.inner.is_ending.store(true, Ordering::Relaxed);
        let settings = self.inner.parts.settings.view().await;
        let are_kept = settings.file.app.keep_browsers_on_exit;
        let with_password = self.with_password().await;
        let mut ids = with_password.clone();
        // These end with their channel, and an archive or a file with the program that writes it.
        let is_ours = |entry: &Entry| {
            entry.pages.is_some()
                || entry.dresser.is_some()
                || entry.wishes.purpose == Purpose::Cookies
                || matches!(
                    entry.state,
                    SessionState::Moving { .. } | SessionState::Sealing { .. }
                )
        };
        for (id, entry) in &*self.entries() {
            if !are_kept || is_ours(entry) {
                ids.push(*id);
            }
        }
        let is_sealing = |state: &SessionState| matches!(state, SessionState::Sealing { .. });
        let is_open = |state: &SessionState| state.is_active() && !is_sealing(state);
        let mut force = false;
        loop {
            self.stop(&ids, force);
            let closed = self.wait_while(&ids, is_open);
            let are_closed = tokio::time::timeout(CLOSES_IN, closed).await.is_ok();
            if are_closed || force && !self.any(&with_password, is_open) {
                break;
            }
            force = true;
        }
        self.wait_while(&ids, is_sealing).await;
    }

    fn any(&self, ids: &[ProfileId], is_so: impl Fn(&SessionState) -> bool) -> bool {
        let entries = self.entries();
        let mut wanted = ids.iter().filter_map(|id| entries.get(id));
        wanted.any(|entry| is_so(&entry.state))
    }

    async fn wait_while(&self, ids: &[ProfileId], is_so: impl Fn(&SessionState) -> bool) {
        while self.any(ids, &is_so) {
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    /// Follows the browsers that have outlived a crash of the program. Call once at the start.
    pub fn find_again(&self, still_open: Vec<(SessionRecord, Process)>) {
        for (record, process) in still_open {
            let (id, wishes) = (record.profile_id, Wishes::default());
            let (entrance, seen) = (record.entrance, record.seen.clone());
            let other_way = record.is_other_way.then_some(entrance.route_id);
            tracing::info!(profile = %id, "a browser has outlived the program");
            let state = SessionState::Running {
                since: record.since,
            };
            let entry = Entry {
                record: Some(record),
                other_way,
                ..Entry::new(state, wishes.clone())
            };
            self.entries().insert(id, entry);
            let browser = Browser::found(process);
            self.see_to_the_end(id, move |this| async move {
                let network = &this.inner.parts.network;
                match network.find_again(entrance, browser.identity()).await {
                    Ok(entrance) => {
                        this.connect(id, &entrance);
                        let guard = this.guard(id, &entrance, &seen, true);
                        this.follow(id, &browser, &entrance, guard, &wishes).await
                    }
                    Err(problem) => {
                        // Its port may lead somebody else to somewhere else from now on.
                        this.end(&browser).await;
                        Err(problem)
                    }
                }
            });
        }
        self.remember();
    }

    /// The profile must be closed as far as the `entries` tell.
    fn begin(&self, entries: &mut Entries, id: ProfileId, wishes: Wishes) {
        entries.insert(id, Entry::new(SessionState::Queued, wishes.clone()));
        self.see_to_the_end(id, move |this| async move { this.open(id, &wishes).await });
    }

    /// Runs the `work` of one session. Whatever happens in it, a profile does not stay
    /// "opening" for ever.
    fn see_to_the_end<W>(&self, id: ProfileId, work: impl FnOnce(Self) -> W + Send + 'static)
    where
        W: Future<Output = Result<(), LaunchProblem>> + Send + 'static,
    {
        let this = self.clone();
        let work = tokio::spawn(work(self.clone()));
        tokio::spawn(async move {
            let ended = work.await.unwrap_or_else(|e| {
                tracing::error!(profile = %id, error = %e, "a session fell over");
                Err(LaunchProblem::Internal)
            });
            this.finish(id, ended).await;
        });
    }

    /// From the queue to the end of the browser.
    async fn open(&self, id: ProfileId, wishes: &Wishes) -> Result<(), LaunchProblem> {
        if wishes.awaits_browser {
            tokio::select! {
                awaited = self.await_browser(id, wishes) => awaited?,
                () = wishes.close.cancelled() => return Ok(()),
            }
        }
        let limits = self.inner.parts.settings.view().await.file.limits;
        let slots = || async { Semaphore::new(limits.parallel_launches as usize) };
        let slots = self.inner.slots.get_or_init(slots).await;
        let (browser, entrance, seen, pages, hands) = {
            let _slot = tokio::select! {
                slot = slots.acquire() => slot,
                () = wishes.close.cancelled() => return Ok(()),
            };
            self.set(id, SessionState::Starting);
            let close = wishes.close.clone();
            let unsealing = |done, whole| SessionState::Unsealing { done, whole };
            let hears = self.hears(id, unsealing, move || !close.is_cancelled());
            let start = tokio::select! {
                start = self.inner.parts.make_ready(id, wishes, hears) => match start {
                    Err(LaunchProblem::NotOpened(SealProblem::Stopped)) => return Ok(()),
                    start => start?,
                },
                () = wishes.close.cancelled() => return Ok(()),
            };
            self.set(id, SessionState::Starting);
            // The network comes first: a browser must not run a moment without it.
            let network = &self.inner.parts.network;
            let entrance = network.open(
                start.card.route_id,
                start.listener_id,
                start.surroundings.datagrams,
                start.surroundings.exit,
            );
            // Its program may take long to start.
            let entrance = tokio::select! {
                entrance = entrance => entrance?,
                () = wishes.close.cancelled() => return Ok(()),
            };
            self.connect(id, &entrance);
            let seen = Seen {
                ip: start.surroundings.exit,
                place: start.surroundings.place.clone(),
                own: hp_platform::net::way_out(),
                is_near: start.surroundings.is_near,
            };
            let parts = &self.inner.parts;
            let mode = wishes.launch_mode.unwrap_or(start.card.launch_mode);
            let hands = match mode {
                LaunchMode::Normal => Hands::Person,
                LaunchMode::Managed => Hands::Both,
            };
            let language = language(&start.identity.machine);
            let prepared = parts.prepare(start, parts.folders.path(id), &entrance, hands);
            let Prepared {
                spec,
                patience,
                has_channel,
                phone,
            } = prepared.await?;
            parts.seals.touched(id);
            let started = if has_channel {
                let started = spawn_with_channel(spec).await;
                started.map(|(child, channel)| (child, Some(channel)))
            } else {
                spawn(spec, true).await.map(|child| (child, None))
            };
            let (child, channel) = started.map_err(|e| start_problem(id, &e))?;
            let (browser, refused) = Browser::started(child);
            let browser = browser.unseen(parts.are_unseen);
            entrance.hold(browser.identity());
            // After a crash the next start must not take its data away from it, even if there
            // is no window yet.
            if let Some(entry) = self.entries().get_mut(&id) {
                entry.record = Some(SessionRecord {
                    profile_id: id,
                    process: browser.identity().clone(),
                    since: parts.clock.now_ms(),
                    entrance: entrance.record,
                    seen: seen.clone(),
                    is_other_way: wishes.way.is_some(),
                });
            }
            self.remember();
            let opens = async {
                let opens = until_open(&browser, refused, patience, wishes);
                let Some(channel) = channel else {
                    return opens.await.map(|is_open| is_open.then_some(None));
                };
                // It may open its window only after it has been spoken to.
                let (view, first_pages) = phone.unzip();
                let mut speaks = tokio::spawn(Pages::connect(channel, language, view));
                let opened = opens.await;
                if !matches!(opened, Ok(true)) {
                    speaks.abort();
                    return opened.map(|_| None);
                }
                let spoken = tokio::select! {
                    spoken = &mut speaks => spoken,
                    () = wishes.close.cancelled() => {
                        // It has a window, so it is closed like any open one.
                        speaks.abort();
                        return Ok(Some(None));
                    }
                };
                match spoken {
                    Ok(Ok(pages)) => {
                        // What the person has taken stays with them.
                        if let Some(Hold::Person { reason }) = &wishes.hold {
                            pages.take(reason.clone());
                        }
                        let pages = Arc::new(pages);
                        if let Some(addresses) = first_pages {
                            let opens = Arc::clone(&pages);
                            // A slow site must not keep the profile "opening".
                            tokio::spawn(async move { opens.begin_with(&addresses).await });
                        }
                        Ok(Some(Some(pages)))
                    }
                    silent => {
                        tracing::warn!(profile = %id, ?silent, "a browser does not listen");
                        Err(LaunchProblem::Silent)
                    }
                }
            };
            match opens.await {
                Ok(Some(pages)) => (browser, entrance, seen, pages, hands),
                // Without a window there is nothing a person could lose.
                other => {
                    browser.end();
                    browser.everybody_left().await;
                    return other.map(|_| ());
                }
            }
        };
        if let Some(entry) = self.entries().get_mut(&id) {
            if hands.has_channel() {
                entry.pages = pages;
            } else {
                entry.dresser = pages;
            }
            let since = self.inner.parts.clock.now_ms();
            entry.state = SessionState::Running { since };
        }
        self.tell();
        self.note(id, true).await;
        let guard = self.guard(id, &entrance, &seen, false);
        self.follow(id, &browser, &entrance, guard, wishes).await
    }

    /// Does the `work` in a browser nobody sees. Its data are in the `folder`.
    async fn unseen<W, T>(
        &self,
        ready: Ready,
        folder: PathBuf,
        close: &CancellationToken,
        work: impl FnOnce(Driver) -> W + Send,
    ) -> Result<T, LaunchProblem>
    where
        W: Future<Output = Result<T, DriveError>> + Send,
    {
        let (id, parts) = (ready.card.id, &self.inner.parts);
        let entrance = parts.network.open(
            ready.card.route_id,
            ready.listener_id,
            ready.surroundings.datagrams,
            ready.surroundings.exit,
        );
        let entrance = entrance.await?;
        let language = language(&ready.identity.machine);
        let prepared = parts.prepare(ready, folder, &entrance, Hands::Ours);
        let Prepared { spec, phone, .. } = prepared.await?;
        let view = phone.map(|(view, _)| view);
        let started = spawn_with_channel(spec).await;
        let (child, channel) = started.map_err(|error| start_problem(id, &error))?;
        let (browser, refused) = Browser::started(child);
        entrance.hold(browser.identity());
        let work = async {
            // Nobody looks at how its mouse moves.
            let driver = Driver::connect(channel, language, view, [0; 32], SPEAKS_IN).await?;
            work(driver).await
        };
        let done = tokio::select! {
            biased;
            Ok(reason) = refused => Err(LaunchProblem::Refused { reason }),
            done = work => done.map_err(|error| {
                tracing::warn!(profile = %id, %error, "a browser aside does not do its work");
                LaunchProblem::Silent
            }),
            () = close.cancelled() => Err(LaunchProblem::Silent),
            () = browser.stay_aside() => Err(LaunchProblem::Internal),
        };
        // It has been asked to close, or its channel is gone, and it closes for that too.
        let _ = tokio::time::timeout(CLOSES_IN, browser.exited()).await;
        browser.end();
        browser.everybody_left().await;
        done
    }

    fn connect(&self, id: ProfileId, entrance: &Entrance) {
        if let Some(entry) = self.entries().get_mut(&id) {
            entry.network = Some(entrance.watch());
        }
    }

    /// Until the browser has ended, by itself or because somebody wanted it to.
    async fn follow(
        &self,
        id: ProfileId,
        browser: &Browser,
        entrance: &Entrance,
        guard: impl Future<Output = ()>,
        wishes: &Wishes,
    ) -> Result<(), LaunchProblem> {
        let internal = |e| {
            tracing::error!(profile = %id, error = %e, "cannot follow a browser");
            LaunchProblem::Internal
        };
        let by_itself = tokio::select! {
            code = browser.exited() => Some(code.map_err(internal)?),
            () = wishes.close.cancelled() => None,
            () = browser.abandoned() => None,
            problem = entrance.lost() => {
                self.end(browser).await;
                return Err(problem);
            }
            () = guard => None,
        };
        if by_itself.is_none() {
            self.set(id, SessionState::Closing { stuck: false });
            browser.ask_to_close();
            let patience = async {
                tokio::time::sleep(CLOSES_IN).await;
                if self.entries().get(&id).is_some_and(|it| it.next.is_some()) {
                    // The person waits for it to open again, not for its questions.
                    return;
                }
                self.set(id, SessionState::Closing { stuck: true });
                std::future::pending::<()>().await;
            };
            tokio::select! {
                code = browser.exited() => { code.map_err(internal)?; }
                () = wishes.force.cancelled() => browser.end(),
                () = patience => browser.end(),
            }
            browser.exited().await.map_err(internal)?;
        }
        browser.everybody_left().await;
        match by_itself {
            None | Some(0) => Ok(()),
            Some(code) => Err(LaunchProblem::Crashed { code }),
        }
    }

    /// Ends a browser that has lost its network: what it goes to next may be another's.
    async fn end(&self, browser: &Browser) {
        browser.ask_to_close();
        if tokio::time::timeout(CLOSES_IN, browser.exited())
            .await
            .is_err()
        {
            browser.end();
        }
        browser.everybody_left().await;
    }

    async fn finish(&self, id: ProfileId, ended: Result<(), LaunchProblem>) {
        let was_open = self.entries().get(&id).is_some_and(|entry| {
            matches!(
                entry.state,
                SessionState::Running { .. } | SessionState::Closing { .. }
            )
        });
        if was_open {
            self.note(id, false).await;
        }
        let ended = self.seal_again(id, ended).await;
        let is_wanted_again = |entry: &Entry| entry.next.is_some();
        let goes_on = ended.is_ok() && self.entries().get(&id).is_some_and(is_wanted_again);
        // Somebody else works with the data: they are not ours to erase now.
        if ended != Err(LaunchProblem::InUse) && !goes_on {
            self.erase_disposable(id).await;
        }
        if self.let_go(id, ended) {
            self.tell_of_profiles();
        }
        self.remember();
        self.tell();
    }

    /// Closes a session, or begins the next one: until this moment the person could change their
    /// mind about that. Tells whether the profile is locked now.
    fn let_go(&self, id: ProfileId, ended: Result<(), LaunchProblem>) -> bool {
        let mut entries = self.entries();
        let Some(entry) = entries.get_mut(&id) else {
            return false;
        };
        match (ended, entry.next.take()) {
            (Ok(()), Some(wishes)) => {
                self.begin(&mut entries, id, wishes);
                false
            }
            (Ok(()), None) => {
                entries.remove(&id);
                self.seals().leave(id)
            }
            (Err(problem), _) => {
                tracing::warn!(profile = %id, ?problem, "a profile is not open");
                // What lies in the open is sealed with its key.
                let is_sealed = !matches!(problem, LaunchProblem::NotSealed(_));
                *entry = Entry::new(SessionState::Failed(problem), entry.wishes.clone());
                is_sealed && self.seals().leave(id)
            }
        }
    }

    /// A disposable profile leaves nothing behind.
    async fn erase_disposable(&self, id: ProfileId) {
        let parts = &self.inner.parts;
        let card = parts.store.profiles().get(id).await;
        if !card.is_ok_and(|card| card.kind == ProfileKind::Disposable) {
            return;
        }
        let folder = parts.folders.path(id);
        let erased = tokio::task::spawn_blocking(move || match std::fs::remove_dir_all(&folder) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        });
        // The next start erases once more before it begins.
        if let Ok(Err(e)) = erased.await {
            tracing::warn!(profile = %id, error = %e, "the data of a profile are not erased yet");
        }
    }

    /// Writes down when a profile was opened or closed.
    async fn note(&self, id: ProfileId, opened: bool) {
        let parts = &self.inner.parts;
        match parts.store.profiles().note_session(id, opened).await {
            Ok(()) => {
                let revision = parts.profiles.bump();
                let _ = parts.events.send(CoreEvent::ProfilesChanged { revision });
            }
            // The program may be ending.
            Err(e) => tracing::info!(profile = %id, error = %e, "a session is not noted"),
        }
    }

    fn set(&self, id: ProfileId, state: SessionState) {
        if let Some(entry) = self.entries().get_mut(&id) {
            entry.state = state;
        }
        self.tell();
    }

    fn remember(&self) {
        let entries = self.entries();
        let records = entries.values().filter_map(|entry| entry.record.clone());
        let records = records.collect();
        self.inner
            .parts
            .state
            .change(|state| state.sessions = records);
    }

    fn tell(&self) {
        // No subscriber is not an error: events are for whoever listens.
        let _ = self.inner.parts.events.send(CoreEvent::SessionsChanged);
    }

    fn checks(&self) -> MutexGuard<'_, HashMap<ProfileId, Checking>> {
        let checking = self.inner.checking.lock();
        checking.unwrap_or_else(PoisonError::into_inner)
    }

    fn entries(&self) -> MutexGuard<'_, Entries> {
        self.inner
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a browser speaks through a channel.
fn language(machine: &Machine) -> Language {
    match machine {
        Machine::AliasMode { .. } => Language::Cdp,
        Machine::Camoucat { .. } => Language::Juggler,
    }
}

fn start_problem(id: ProfileId, error: &SpawnError) -> LaunchProblem {
    tracing::warn!(profile = %id, %error, "a browser does not start");
    match error {
        SpawnError::NotFound => LaunchProblem::Damaged,
        SpawnError::Blocked => LaunchProblem::Blocked,
        SpawnError::Other(_) => LaunchProblem::Internal,
    }
}

/// Waits for the first window. `false`: the person has changed their mind.
async fn until_open(
    browser: &Browser,
    refused: oneshot::Receiver<String>,
    patience: Duration,
    wishes: &Wishes,
) -> Result<bool, LaunchProblem> {
    // The browser may close its output long before its window appears.
    let mut refused = refused.fuse();
    let window = async {
        while !browser.has_window() {
            tokio::time::sleep(LOOK_EVERY).await;
        }
    };
    let code = tokio::select! {
        biased;
        Ok(reason) = &mut refused => return Err(LaunchProblem::Refused { reason }),
        code = browser.exited() => code,
        () = window => return Ok(true),
        () = wishes.close.cancelled() => return Ok(false),
        () = tokio::time::sleep(patience) => return Err(LaunchProblem::NoWindow),
    };
    if !refused.is_terminated()
        && let Ok(Ok(reason)) = tokio::time::timeout(LAST_WORDS_IN, refused).await
    {
        return Err(LaunchProblem::Refused { reason });
    }
    Err(match code {
        Ok(0) => LaunchProblem::NoWindow,
        Ok(UNTRUSTED) => LaunchProblem::Blocked,
        Ok(code) => LaunchProblem::Crashed { code },
        Err(_) => LaunchProblem::Internal,
    })
}
