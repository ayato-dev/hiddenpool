//! Open profiles (01 §5): starting their browsers a few at a time, following them to their
//! end and finding them again after a crash of HiddenPool.

mod anew;
mod browser;
mod check;
mod cookies;
mod disposable;
#[cfg(target_os = "macos")]
mod dock;
mod gate;
mod guard;
mod held;
mod needed;
mod newest;
mod opening;
mod ready;
mod sealed;
#[cfg(windows)]
mod taskbar;
mod windows;

use std::collections::{HashMap, HashSet};
#[cfg(target_os = "macos")]
use std::path::PathBuf;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use hp_domain::command::fingerprints::Checking;
use hp_domain::command::sessions::{ProfileLaunch, ProfileReroute};
use hp_domain::command::{Ack, Caller};
use hp_domain::event::CoreEvent;
use hp_domain::profile::{LaunchMode, ProfileCard};
use hp_domain::route::CheckReport;
use hp_domain::session::{
    Cut, Hold, LaunchProblem, NewAddress, OnMismatch, SealProblem, Session, SessionState,
};
use hp_domain::settings::DirectPolicy;
use hp_domain::{AgentId, Clock, ProfileId, RouteId};
use hp_platform::PlatformError;
use hp_platform::held::is_in_use;
use hp_platform::memory::Keeper;
use hp_platform::process::Process;
use hp_platform::sync::lock;
use hp_store::{Store, StoreError};
use tokio::sync::{OnceCell, Semaphore};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::checks::ChecksService;
use crate::engines::EnginesService;
use crate::error::CoreError;
use crate::events::Events;
use crate::extensions::ExtensionsService;
use crate::memory::MemoryService;
use crate::network::{Entrance, NetworkService, Watch};
use crate::pages::{Pages, PagesError, Task, Worker};
use crate::places::Places;
use crate::profiles::{DrawIcon, ProfileFolders, ProfilesService};
use crate::run_state::{SessionRecord, StateFile};
use crate::seal::SealService;
use crate::settings::SettingsService;
use browser::Browser;
pub(crate) use cookies::{CookieWork, CookiesDone};
pub(crate) use guard::Seen;
use held::{Held, Place};
use opening::STOPPED;
use sealed::is_sealing;
pub(crate) use sealed::judge;
use windows::Windows;

/// A browser that has not closed after this long is probably asking the person something.
const CLOSES_IN: Duration = Duration::from_secs(10);
/// How often somebody looks whether another program has let go of the data of a profile.
const LETS_GO_IN: Duration = Duration::from_secs(15);
/// Clients of agents break a call off after a minute.
const LONGEST_WAIT_S: u16 = 60;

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
    reason = "wishes that have nothing to do with each other"
)]
#[derive(Debug, Clone, Default)]
struct Wishes {
    close: CancellationToken,
    /// Without waiting for the browser.
    force: CancellationToken,
    on_mismatch: OnMismatch,
    on_computer_change: OnMismatch,
    allow_direct: bool,
    /// The same behind a proxy that lets everything through past its server, or may do so.
    allow_bare: bool,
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
    /// Without an icon of its own in the Dock.
    #[cfg(target_os = "macos")]
    as_installed: bool,
}

impl Wishes {
    /// Whether they are the answer to what an earlier start has asked. About a start without a
    /// proxy the window asks before every start of the person, so that is no answer to an agent.
    fn answers(&self, before: &SessionState) -> bool {
        let SessionState::Failed(problem) = before else {
            return false;
        };
        match problem {
            LaunchProblem::Bare { .. } => self.allow_bare,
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
    /// What the next start finds the browser by. `None`: there is none yet, or it ends together
    /// with this program.
    record: Option<SessionRecord>,
    network: Option<Watch>,
    /// For agents, when it was opened for them.
    pages: Option<Arc<Pages>>,
    /// Keeps the screen of a phone in every tab. Agents have nothing to do with it.
    dresser: Option<Arc<Pages>>,
    /// Nothing goes out of it now.
    cut: Option<Cut>,
    /// The way it goes online by until it closes.
    route_id: Option<RouteId>,
    new_address: Option<NewAddress>,
    /// It closes only to open again like this.
    next: Option<Wishes>,
    #[cfg(windows)]
    worn: Option<taskbar::Worn>,
    /// The folder with the copy its browser runs from.
    #[cfg(target_os = "macos")]
    copy: Option<PathBuf>,
}

impl Entry {
    fn new(state: SessionState, wishes: Wishes) -> Self {
        Self {
            state,
            wishes,
            record: None,
            network: None,
            pages: None,
            dresser: None,
            cut: None,
            route_id: None,
            new_address: None,
            next: None,
            #[cfg(windows)]
            worn: None,
            #[cfg(target_os = "macos")]
            copy: None,
        }
    }

    /// What it opens with when it closes only to open again.
    fn goes_on(&self) -> Wishes {
        let before = &self.wishes;
        let hold = self.pages.as_deref().map(Pages::hold);
        Wishes {
            on_mismatch: before.on_mismatch,
            allow_direct: before.allow_direct,
            allow_bare: before.allow_bare,
            launch_mode: before.launch_mode,
            way: before.way,
            goes_on: before.goes_on || !self.state.is_opening(),
            is_of_person: before.is_of_person,
            hold: hold.or_else(|| before.hold.clone()),
            ..Wishes::default()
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
    pub memory: MemoryService,
    pub engines: EnginesService,
    pub extensions: ExtensionsService,
    pub seals: SealService,
    pub network: NetworkService,
    pub checks: ChecksService,
    pub places: Places,
    pub state: Arc<StateFile>,
    pub events: Events,
    pub draw_icon: DrawIcon,
    /// Browsers work without windows: for tests.
    pub are_unseen: bool,
}

struct Inner {
    parts: Parts,
    slots: OnceCell<Semaphore>,
    entries: Mutex<Entries>,
    checking: Mutex<HashMap<ProfileId, Checking>>,
    /// Profiles whose data go as soon as another program lets go of them.
    kept: Mutex<HashSet<ProfileId>>,
    /// Checks of fingerprints go one after another.
    turn: tokio::sync::Mutex<()>,
    /// The program ends, and no profile opens any more.
    is_ending: AtomicBool,
    windows: Windows,
    #[cfg(windows)]
    buttons: taskbar::Buttons,
    #[cfg(target_os = "macos")]
    dock: dock::Dock,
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
                #[cfg(target_os = "macos")]
                dock: dock::Dock::new(&parts.engines.components),
                parts,
                slots: OnceCell::new(),
                entries: Mutex::new(HashMap::new()),
                checking: Mutex::default(),
                kept: Mutex::default(),
                turn: tokio::sync::Mutex::default(),
                is_ending: AtomicBool::new(false),
                windows: Windows::default(),
                #[cfg(windows)]
                buttons: taskbar::Buttons::default(),
            }),
        }
    }

    /// Whether disposable profiles are kept off the disk here, and how that comes.
    pub fn memory(&self) -> &MemoryService {
        &self.inner.parts.memory
    }

    pub fn list(&self) -> Vec<Session> {
        self.entries()
            .iter()
            .map(|(id, entry)| Session {
                profile_id: *id,
                state: entry.state.clone(),
                network: entry.network.as_ref().map(Watch::state),
                cut: entry.cut.clone(),
                route_id: entry.route_id,
                new_address: entry.new_address.clone(),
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
            allow_bare,
            launch_mode,
            wait_s,
        } = request;
        // Held first: what is true of the cards now has to be true when their browsers start.
        let mut held = self.hold(&ids, &SessionState::Queued);
        self.make_sure_not_ending()?;
        for id in &ids {
            self.usable(*id).await?;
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
                allow_bare,
                launch_mode,
                awaits_browser: *caller == Caller::Ui,
                is_of_person: !matches!(caller, Caller::Mcp { .. }),
                ..Wishes::default()
            };
            // A person has answered the question an agent has run into: it opens for both of them.
            if let Some(before) = before.filter(|before| wishes.answers(&before.state)) {
                wishes.launch_mode = launch_mode.or(before.wishes.launch_mode);
                // One question may follow another, and what was allowed at the first one stands.
                let is_same = before.wishes.is_of_person == wishes.is_of_person;
                wishes.allow_bare |= is_same && before.wishes.allow_bare;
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

    /// Refuses when the program ends. Call with the profiles held or the entries locked: whatever has
    /// begun before that is waited for.
    fn make_sure_not_ending(&self) -> Result<(), CoreError> {
        if self.inner.is_ending.load(Ordering::Relaxed) {
            return Err(CoreError::AtWork);
        }
        Ok(())
    }

    /// The card of a profile, unless it is in the bin or locked.
    async fn usable(&self, id: ProfileId) -> Result<ProfileCard, CoreError> {
        let card = self.inner.parts.store.profiles().get(id).await?;
        if card.deleted_at.is_some() {
            return Err(StoreError::ProfileInTrash(id).into());
        }
        if card.is_locked() {
            return Err(StoreError::Locked(id).into());
        }
        Ok(card)
    }

    /// Open profiles close and open again with their pages, by another way. Those that are opening
    /// take it at once.
    pub async fn reroute(&self, request: ProfileReroute) -> Result<Ack, CoreError> {
        let ProfileReroute {
            profile_ids: ids,
            route_id,
            only_now,
            allow_bare,
        } = request;
        let parts = &self.inner.parts;
        let refused = |reason| CoreError::Invalid {
            field: "route_id",
            reason,
        };
        let is_direct = route_id == RouteId::DIRECT;
        if (is_direct || allow_bare)
            && parts.settings.view().await.db.launch_direct_policy == DirectPolicy::Deny
        {
            return Err(refused("direct_forbidden"));
        }
        // The browser that is open has something to lose, so a way that is no better is refused.
        let checks = &parts.checks;
        let report = checks.for_launch(route_id, Uuid::new_v4(), allow_bare);
        let report = report.await.ok().filter(CheckReport::works);
        if !is_direct {
            let report = report.ok_or(refused("way_broken"))?;
            let hides = parts.make_sure_it_hides(&report, allow_bare).await;
            hides.map_err(|problem| match problem {
                LaunchProblem::Bare { is_sure: true, .. } => refused("way_bare"),
                _ => refused("way_unsure"),
            })?;
        }
        if !only_now {
            let rows = parts.store.profiles();
            rows.assign_routes(ids.clone(), vec![route_id]).await?;
        }
        {
            let mut entries = self.entries();
            self.make_sure_not_ending()?;
            for id in &ids {
                let Some(entry) = entries.get_mut(id) else {
                    continue;
                };
                let is_opening = entry.state.is_opening();
                if !is_opening && !matches!(entry.state, SessionState::Running { .. }) {
                    continue;
                }
                let mut next = entry.goes_on();
                let has_way = !is_opening || entry.network.is_some();
                let wishes = if has_way {
                    &mut next
                } else {
                    &mut entry.wishes
                };
                // The person has chosen the place.
                wishes.on_mismatch = OnMismatch::Fit;
                wishes.allow_direct = true;
                wishes.allow_bare = allow_bare;
                wishes.way = only_now.then_some(route_id);
                if has_way {
                    entry.next = Some(next);
                    entry.wishes.close.cancel();
                }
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

    /// The person has opened one of these for themselves, has taken it from an agent or writes it
    /// into a file.
    pub fn with_person(&self, ids: &[ProfileId]) -> bool {
        let entries = self.entries();
        ids.iter().filter_map(|id| entries.get(id)).any(|entry| {
            let hold = entry.pages.as_deref().map(Pages::hold);
            let is_held = matches!(hold, None | Some(Hold::Person { .. }));
            // One that an agent opens has no pages yet.
            let is_theirs = entry.wishes.is_of_person || is_held && !entry.state.is_opening();
            entry.state.is_active() && is_theirs
        })
    }

    /// Refuses an agent when another one works with a profile it wants to close. The person may
    /// close all of them.
    pub fn make_sure_no_other_agent(
        &self,
        ids: &[ProfileId],
        caller: &Caller,
    ) -> Result<(), PagesError> {
        if !matches!(caller, Caller::Mcp { .. }) {
            return Ok(());
        }
        let worker = Worker::of(caller);
        let entries = self.entries();
        let entries = ids.iter().filter_map(|id| entries.get(id));
        let mut pages = entries.filter_map(|entry| entry.pages.as_ref());
        pages.try_for_each(|pages| pages.make_sure_no_other(&worker))
    }

    /// Whether one of these would open now and go straight to the network, with nobody asked
    /// about it. `allow_direct`: as whoever opens them says.
    pub async fn goes_direct(
        &self,
        ids: &[ProfileId],
        purpose: Purpose,
        allow_direct: bool,
    ) -> bool {
        let parts = &self.inner.parts;
        let wishes = Wishes {
            allow_direct,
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
                if !self.tells_of_open_data(*id, &entry.state) {
                    entries.remove(id);
                }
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
        if let Some(open) = ids.iter().find(|id| is_active(&entries, **id)) {
            return Err(CoreError::ProfileRunning(*open));
        }
        Ok(())
    }

    /// Before the program ends: closes every browser, or leaves them to the next start. Those
    /// with a password are always closed and sealed, however long that takes.
    pub async fn wind_up(&self) {
        self.inner.is_ending.store(true, Ordering::Relaxed);
        let settings = self.inner.parts.settings.view().await;
        let are_kept = settings.file.app.keep_browsers_on_exit;
        let with_password = self.seal_before_the_end().await;
        let mut ids = with_password.clone();
        for (id, entry) in &*self.entries() {
            // A start, cookies on their way and an archive are work of this program, and so is a
            // browser that closes to open again.
            if !are_kept || entry.record.is_none() || entry.next.is_some() {
                ids.push(*id);
            }
        }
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
        let mut news = self.inner.parts.events.subscribe();
        while self.any(ids, &is_so) {
            // Whatever has passed unheard, the next look tells.
            let _ = news.recv().await;
        }
    }

    /// Follows the browsers that have outlived a crash of the program. Call once at the start.
    pub fn find_again(&self, still_open: Vec<(SessionRecord, Process)>) {
        for (record, process) in still_open {
            let id = record.profile_id;
            let (mut entrance, seen) = (record.entrance, record.seen.clone());
            let in_memory = record.in_memory;
            let wishes = Wishes {
                // Somebody has agreed to that when it opened.
                allow_direct: entrance.route_id == RouteId::DIRECT,
                ..Wishes::default()
            };
            // Versions up to 0.2.2 have written it down only once.
            entrance.approved = entrance.approved.or(seen.ip);
            tracing::info!(profile = %id, "a browser has outlived the program");
            let state = SessionState::Running {
                since: record.since,
            };
            let entry = Entry {
                record: Some(record),
                route_id: Some(entrance.route_id),
                #[cfg(target_os = "macos")]
                copy: self.inner.dock.found(id),
                ..Entry::new(state, wishes.clone())
            };
            self.entries().insert(id, entry);
            #[cfg(windows)]
            self.put_into_taskbar(id, process.identity());
            let folder = self.inner.parts.folders.path(id);
            let windows = self.inner.windows.clone();
            self.see_to_the_end(id, move |this| async move {
                let keeper = Keeper::over(&folder).await;
                let has_files = !in_memory || keeper.is_some();
                let browser = Browser::found(process, keeper, windows);
                if !has_files {
                    return has_lost_files(&browser).await;
                }
                let network = &this.inner.parts.network;
                // It may take minutes to begin again.
                let entrance = tokio::select! {
                    entrance = network.find_again(entrance, browser.identity()) => entrance,
                    code = browser.exited() => return this.has_ended(id, &browser, code).await,
                    () = browser.lost_files() => return has_lost_files(&browser).await,
                    () = is_unwanted(&browser, &wishes) => {
                        this.set(id, SessionState::Closing { stuck: false });
                        this.end(id, &browser, &wishes).await;
                        return Ok(());
                    }
                };
                match entrance {
                    Ok(entrance) => {
                        this.connect(id, &entrance);
                        let guard = this.guard(id, &entrance, &seen, true);
                        this.follow(id, &browser, &entrance, guard, &wishes).await
                    }
                    Err(problem) => {
                        // Its port may lead somebody else to somewhere else from now on.
                        this.end(id, &browser, &wishes).await;
                        Err(problem)
                    }
                }
            });
        }
        self.remember();
    }

    /// The profile must be closed as far as the `entries` tell.
    fn begin(&self, entries: &mut Entries, id: ProfileId, wishes: Wishes) {
        entries.insert(id, Entry::new(SessionState::Queued, wishes));
        self.see_to_the_end(id, move |this| async move { this.open(id).await });
    }

    fn wishes(&self, id: ProfileId) -> Wishes {
        let entries = self.entries();
        entries
            .get(&id)
            .map_or_default(|entry| entry.wishes.clone())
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
            let ended = if ended == Err(STOPPED) { Ok(()) } else { ended };
            this.finish(id, ended).await;
        });
    }

    fn connect(&self, id: ProfileId, entrance: &Entrance) {
        if let Some(entry) = self.entries().get_mut(&id) {
            entry.network = Some(entrance.watch());
            entry.route_id = Some(entrance.record.route_id);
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
        // Until the browser is gone, however long it takes to close.
        let mut lost = pin!(async {
            tokio::select! {
                problem = entrance.lost() => problem,
                // Nobody would look after the way any more.
                () = guard => LaunchProblem::NetworkLost,
            }
        });
        tokio::select! {
            code = browser.exited() => return self.has_ended(id, browser, code).await,
            () = browser.lost_files() => return has_lost_files(browser).await,
            () = is_unwanted(browser, wishes) => {}
            problem = &mut lost => {
                self.end(id, browser, wishes).await;
                return Err(problem);
            }
        }
        self.set(id, SessionState::Closing { stuck: false });
        let ask = async {
            browser.ask_to_close();
            // Whoever would rather stay may close the last window later. Then no page is left that
            // could ask anything.
            browser.abandoned().await;
            browser.ask_to_close();
            std::future::pending::<()>().await;
        };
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
            _ = browser.exited() => {}
            () = ask => {}
            () = wishes.force.cancelled() => browser.end().await,
            () = patience => browser.end().await,
            // The person wanted it closed anyway.
            _ = lost => browser.end().await,
        }
        browser.exited().await.map_err(cannot_follow(id))?;
        self.everybody_left(id, browser).await;
        Ok(())
    }

    /// Ends a browser that has no network: what it goes to next may be another's.
    async fn end(&self, id: ProfileId, browser: &Browser, wishes: &Wishes) {
        browser.ask_to_close();
        tokio::select! {
            _ = browser.exited() => {}
            () = wishes.force.cancelled() => browser.end().await,
            () = tokio::time::sleep(CLOSES_IN) => browser.end().await,
        }
        self.everybody_left(id, browser).await;
    }

    async fn finish(&self, id: ProfileId, ended: Result<(), LaunchProblem>) {
        let was_open = self.entries().get(&id).is_some_and(|entry| {
            let has_state = matches!(
                entry.state,
                SessionState::Running { .. } | SessionState::Closing { .. }
            );
            // One without a way was only held.
            has_state && entry.route_id.is_some()
        });
        if was_open {
            self.note(id, false).await;
        }
        #[cfg(target_os = "macos")]
        self.take_from_dock(id);
        // One that goes on works with the same open data.
        if ended.is_err() || !self.opens_again(id) {
            let mut ended = self.seal_again(id, ended).await;
            // Somebody else works with the data: they are not ours to erase now.
            if ended != Err(LaunchProblem::InUse) {
                ended = self.erase_disposable(id).await.and(ended);
            }
            if let Err(LaunchProblem::NotErased | LaunchProblem::NotSealed(SealProblem::Busy)) =
                ended
            {
                self.clear_up_later(id);
            }
            if self.is_outdated(id) {
                self.give_newest_at_last(Some(id)).await;
            }
            if self.let_go(id, ended) {
                self.tell_of_profiles();
            }
        }
        self.remember();
        self.tell();
    }

    /// Begins the next session of a profile that has closed only for that: until this moment the
    /// person could change their mind.
    fn opens_again(&self, id: ProfileId) -> bool {
        let mut entries = self.entries();
        let Some(entry) = entries.get_mut(&id) else {
            return false;
        };
        if let Some(wishes) = entry.next.take() {
            self.begin(&mut entries, id, wishes);
            return true;
        }
        if matches!(entry.state, SessionState::Running { .. }) {
            // The browser has ended by itself, and it is too late to want another way for it.
            entry.state = SessionState::Closing { stuck: false };
        }
        false
    }

    /// Whatever still lies in the open goes as at the end of every session. Whoever works with the
    /// profile does it at the end anyway, and then it is not held.
    fn clear_up(&self, held: &mut Held, id: ProfileId) {
        if held.pass(id).is_some() {
            self.see_to_the_end(id, |_| async { Ok(()) });
        }
    }

    /// Another program holds something of the profile, a document that was opened from its browser
    /// for example, and nobody tells when it lets go.
    fn clear_up_later(&self, id: ProfileId) {
        if !lock(&self.inner.kept).insert(id) {
            return;
        }
        let this = self.clone();
        tokio::spawn(async move {
            let folder = this.inner.parts.folders.path(id);
            loop {
                tokio::time::sleep(LETS_GO_IN).await;
                if !is_in_use(&folder) {
                    break;
                }
            }
            lock(&this.inner.kept).remove(&id);
            if let Ok(card) = this.inner.parts.store.profiles().get(id).await {
                this.erase_late(&[card]).await;
            }
            if let Err(error) = this.seal_late(&[id]).await {
                tracing::error!(profile = %id, %error, "open data stay for now");
            }
        });
    }

    /// Closes a session. Tells whether the profile is locked now.
    fn let_go(&self, id: ProfileId, ended: Result<(), LaunchProblem>) -> bool {
        let mut entries = self.entries();
        let Some(entry) = entries.get_mut(&id) else {
            return false;
        };
        match ended {
            Ok(()) => {
                entries.remove(&id);
                self.seals().leave(id)
            }
            Err(problem) => {
                tracing::warn!(profile = %id, problem = problem.name(), "a profile is not open");
                // What lies in the open is sealed with its key.
                let is_sealed = !matches!(problem, LaunchProblem::NotSealed(_));
                *entry = Entry::new(SessionState::Failed(problem), entry.wishes.clone());
                is_sealed && self.seals().leave(id)
            }
        }
    }

    /// Writes down when a profile was opened or closed.
    async fn note(&self, id: ProfileId, opened: bool) {
        let parts = &self.inner.parts;
        match parts.store.profiles().note_session(id, opened).await {
            Ok(()) => self.tell_of_profiles(),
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
        // Read in the turn of the file, or an older list could come last.
        self.inner.parts.state.change(|state| {
            let entries = self.entries();
            let records = entries.values().filter_map(|entry| entry.record.clone());
            state.sessions = records.collect();
        });
    }

    fn tell(&self) {
        self.inner.parts.events.tell(CoreEvent::SessionsChanged);
    }

    /// The cards of the profiles are not what they were.
    pub fn tell_of_profiles(&self) {
        let parts = &self.inner.parts;
        let revision = parts.profiles.bump();
        parts.events.tell(CoreEvent::ProfilesChanged { revision });
        #[cfg(windows)]
        self.inner.buttons.look_again();
    }

    fn checks(&self) -> MutexGuard<'_, HashMap<ProfileId, Checking>> {
        lock(&self.inner.checking)
    }

    fn entries(&self) -> MutexGuard<'_, Entries> {
        lock(&self.inner.entries)
    }
}

fn cannot_follow(id: ProfileId) -> impl FnOnce(PlatformError) -> LaunchProblem {
    move |error| {
        tracing::error!(profile = %id, %error, "cannot follow a browser");
        LaunchProblem::Internal
    }
}

/// Waits until the person closes the browser, here or by its last window.
async fn is_unwanted(browser: &Browser, wishes: &Wishes) {
    tokio::select! {
        () = wishes.close.cancelled() => {}
        () = browser.abandoned() => {}
    }
}

/// Ends a browser whose files were only in memory and are gone: it has nothing left to put in
/// order.
async fn has_lost_files(browser: &Browser) -> Result<(), LaunchProblem> {
    browser.end().await;
    Err(LaunchProblem::MemoryLost)
}
