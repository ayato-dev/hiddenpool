//! Open profiles (01 §5): starting their browsers a few at a time, following them to their
//! end and finding them again after a crash of HiddenPool.

mod browser;
mod check;
mod gate;

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::FutureExt as _;
use futures::future::FusedFuture as _;
use hp_domain::command::fingerprints::Checking;
use hp_domain::command::sessions::ProfileLaunch;
use hp_domain::event::CoreEvent;
use hp_domain::identity::{Identity, Monitor, ReplaceReason, ScreenSize};
use hp_domain::profile::{LaunchOptions, ProfileCard, ProfileKind};
use hp_domain::route::{DatagramCheck, Place, Way};
use hp_domain::session::{LaunchProblem, OnMismatch, Session, SessionState};
use hp_domain::settings::DirectPolicy;
use hp_domain::{Clock, ProfileId, RouteId};
use hp_engines::{Launch, Network, Packages, PackagesError};
use hp_platform::process::{SpawnError, SpawnSpec, spawn};
use hp_store::Store;
use tokio::sync::{OnceCell, Semaphore, broadcast, oneshot};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::checks::ChecksService;
use crate::error::CoreError;
use crate::network::{Entrance, NetworkService, Watch};
use crate::places::Places;
use crate::profiles::{ProfileFolders, ProfilesService};
use crate::run_state::{SessionRecord, StateFile};
use crate::settings::SettingsService;
use browser::{Browser, LOOK_EVERY};
use gate::{Accepted, Verdict};

/// A browser that has not closed after this long is probably asking the person something.
const CLOSES_IN: Duration = Duration::from_secs(10);
/// How often a profile that has lost its address looks whether it is back.
const LOOKS_AGAIN_IN: Duration = Duration::from_secs(10);
/// The last words of a browser may come after its end.
const LAST_WORDS_IN: Duration = Duration::from_secs(1);
/// `STATUS_INVALID_IMAGE_HASH`: Windows does not trust a file of the browser.
const UNTRUSTED: u32 = 0xC000_0428;

/// What a person wants from an open profile.
#[derive(Debug, Clone, Default)]
struct Wishes {
    close: CancellationToken,
    /// Without waiting for the browser.
    force: CancellationToken,
    on_mismatch: OnMismatch,
    on_computer_change: OnMismatch,
    allow_direct: bool,
    /// Only the fingerprint is looked at: nothing of the profile changes, and it may be open.
    is_check: bool,
}

struct Entry {
    state: SessionState,
    wishes: Wishes,
    record: Option<SessionRecord>,
    network: Option<Watch>,
}

/// A profile nothing stands in the way of.
struct Ready {
    /// The entrance it is going to have.
    listener_id: Uuid,
    /// Whether it goes through Tor, where other sites are.
    onion: bool,
    card: ProfileCard,
    identity: Identity,
    executable: PathBuf,
    /// Of Chromium or Firefox inside.
    browser_version: String,
    /// The address sites will see, when somebody has asked.
    exit: Option<IpAddr>,
    /// Where that address is.
    place: Option<Place>,
    monitor: Option<ScreenSize>,
    datagrams: bool,
}

/// What the service works with.
pub(crate) struct Parts {
    pub store: Store,
    pub clock: Arc<dyn Clock>,
    pub settings: SettingsService,
    pub profiles: ProfilesService,
    pub folders: ProfileFolders,
    pub packages: Packages,
    pub network: NetworkService,
    pub checks: ChecksService,
    pub places: Places,
    pub state: Arc<StateFile>,
    pub events: broadcast::Sender<CoreEvent>,
}

struct Inner {
    parts: Parts,
    slots: OnceCell<Semaphore>,
    entries: Mutex<HashMap<ProfileId, Entry>>,
    checking: Mutex<HashMap<ProfileId, Checking>>,
    /// Checks of fingerprints go one after another.
    turn: tokio::sync::Mutex<()>,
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
            })
            .collect()
    }

    /// Answers at once; [`Self::list`] tells how far each of them is.
    pub async fn launch(&self, request: ProfileLaunch) -> Result<(), CoreError> {
        let ProfileLaunch {
            profile_ids: ids,
            on_geo_mismatch,
            on_computer_change,
            allow_direct,
        } = request;
        for id in &ids {
            // A profile that is not there or in the bin is refused before anything starts.
            let card = self.inner.parts.store.profiles().get(*id).await?;
            if card.deleted_at.is_some() {
                return Err(hp_store::StoreError::ProfileInTrash(*id).into());
            }
        }
        for id in ids {
            let wishes = Wishes {
                on_mismatch: on_geo_mismatch,
                on_computer_change,
                allow_direct,
                ..Wishes::default()
            };
            {
                let mut entries = self.entries();
                if entries
                    .get(&id)
                    .is_some_and(|entry| entry.state.is_active())
                {
                    continue;
                }
                let entry = Entry {
                    state: SessionState::Queued,
                    wishes: wishes.clone(),
                    record: None,
                    network: None,
                };
                entries.insert(id, entry);
            }
            self.see_to_the_end(id, move |this| async move { this.open(id, &wishes).await });
        }
        self.tell();
        Ok(())
    }

    pub fn stop(&self, ids: &[ProfileId], force: bool) {
        let mut entries = self.entries();
        for id in ids {
            let Some(entry) = entries.get(id) else {
                continue;
            };
            if !entry.state.is_active() {
                entries.remove(id);
                continue;
            }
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
        let open = |id: &ProfileId| entries.get(id).is_some_and(|entry| entry.state.is_active());
        if ids.iter().any(open) {
            return Err(CoreError::ProfileRunning);
        }
        Ok(())
    }

    /// Before the program ends: closes every browser, or leaves them to the next start.
    pub async fn wind_up(&self) {
        let settings = self.inner.parts.settings.view().await;
        if settings.file.app.keep_browsers_on_exit {
            return;
        }
        let ids: Vec<ProfileId> = self.entries().keys().copied().collect();
        for force in [false, true] {
            self.stop(&ids, force);
            let closed = tokio::time::timeout(CLOSES_IN, self.all_closed()).await;
            if closed.is_ok() {
                return;
            }
        }
    }

    async fn all_closed(&self) {
        while self.entries().values().any(|entry| entry.state.is_active()) {
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    /// Follows the browsers that have outlived a crash of the program. Call once at the start.
    pub fn find_again(&self) {
        let records = self.inner.parts.state.state().sessions.clone();
        for record in records {
            let Some(process) = record.process.find() else {
                continue;
            };
            let (id, wishes) = (record.profile_id, Wishes::default());
            let entrance = record.entrance;
            tracing::info!(profile = %id, "a browser has outlived the program");
            let entry = Entry {
                state: SessionState::Running {
                    since: record.since,
                },
                wishes: wishes.clone(),
                record: Some(record),
                network: None,
            };
            self.entries().insert(id, entry);
            let browser = Browser::found(process);
            self.see_to_the_end(id, move |this| async move {
                let network = &this.inner.parts.network;
                match network.find_again(entrance, browser.identity()).await {
                    Ok(entrance) => {
                        this.connect(id, &entrance);
                        // The last check has been the one before its start.
                        let way = this.inner.parts.store.routes().get(RouteId::DIRECT).await;
                        let last = way.ok().and_then(|way| way.last_check);
                        let place = last.and_then(|last| last.place);
                        this.follow(id, &browser, &entrance, place.as_ref(), &wishes)
                            .await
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
        let limits = self.inner.parts.settings.view().await.file.limits;
        let slots = || async { Semaphore::new(limits.parallel_launches as usize) };
        let slots = self.inner.slots.get_or_init(slots).await;
        let (browser, entrance, place) = {
            let _slot = tokio::select! {
                slot = slots.acquire() => slot,
                () = wishes.close.cancelled() => return Ok(()),
            };
            self.set(id, SessionState::Starting);
            let start = tokio::select! {
                start = self.make_ready(id, wishes) => start?,
                () = wishes.close.cancelled() => return Ok(()),
            };
            // The network comes first: a browser must not run a moment without it.
            let network = &self.inner.parts.network;
            let entrance = network
                .open(start.card.route_id, start.listener_id, start.datagrams)
                .await?;
            self.connect(id, &entrance);
            let place = start.place.clone();
            let folder = self.inner.parts.folders.path(id);
            let (spec, patience) = self.prepare(start, folder, &entrance, false).await?;
            let child = spawn(spec, true).await.map_err(|e| start_problem(id, &e))?;
            let (browser, refused) = Browser::started(child);
            entrance.hold(browser.identity());
            match until_open(&browser, refused, patience, wishes).await {
                Ok(true) => (browser, entrance, place),
                // Without a window there is nothing a person could lose.
                other => {
                    browser.end();
                    browser.everybody_left().await;
                    return other.map(|_| ());
                }
            }
        };
        let since = self.inner.parts.clock.now_ms();
        if let Some(entry) = self.entries().get_mut(&id) {
            entry.state = SessionState::Running { since };
            entry.record = Some(SessionRecord {
                profile_id: id,
                process: browser.identity().clone(),
                since,
                entrance: entrance.record,
            });
        }
        self.remember();
        self.tell();
        self.note(id, true).await;
        self.follow(id, &browser, &entrance, place.as_ref(), wishes)
            .await
    }

    fn connect(&self, id: ProfileId, entrance: &Entrance) {
        if let Some(entry) = self.entries().get_mut(&id) {
            entry.network = Some(entrance.watch());
        }
    }

    /// Everything that may stand in the way of a start, the quickest first.
    async fn make_ready(&self, id: ProfileId, wishes: &Wishes) -> Result<Ready, LaunchProblem> {
        let internal = |e: &dyn std::fmt::Display| {
            tracing::error!(profile = %id, error = %e, "cannot get a profile ready");
            LaunchProblem::Internal
        };
        let parts = &self.inner.parts;
        let card = parts.store.profiles().get(id).await;
        let card = card.map_err(|e| internal(&e))?;
        let is_direct = card.route_id == RouteId::DIRECT;
        if is_direct && !wishes.allow_direct && !card.skip_direct_prompt {
            match parts.settings.view().await.db.launch_direct_policy {
                DirectPolicy::Deny => return Err(LaunchProblem::DirectForbidden),
                // A check visits no site.
                DirectPolicy::Ask if !wishes.is_check => return Err(LaunchProblem::DirectAsks),
                DirectPolicy::Ask | DirectPolicy::Allow => {}
            }
        }
        let (packages, folder) = (parts.packages.clone(), parts.folders.path(id));
        let (engine, version) = (card.engine.clone(), card.engine_version.clone());
        let is_check = wishes.is_check;
        let executable = tokio::task::spawn_blocking(move || {
            let executable = packages.trusted_executable(&engine, &version);
            let executable = executable.map_err(|e| match e {
                PackagesError::NotInstalled { .. } => LaunchProblem::NotInstalled,
                _ => LaunchProblem::Damaged,
            })?;
            if !is_check && is_taken(&folder) {
                return Err(LaunchProblem::InUse);
            }
            let inside = packages.browser_version(&engine, &version);
            Ok((executable, inside.unwrap_or(version)))
        });
        let executable = executable.await.map_err(|e| internal(&e))??;
        let (executable, browser_version) = executable;
        if card.kind == ProfileKind::Disposable && !is_check {
            // Each start begins from nothing, as another computer.
            let renewed = parts.profiles.regenerate(vec![id]).await;
            renewed.map_err(|e| internal(&e))?;
        }
        let identity = parts.store.identities().get(id).await;
        let (mut identity, _) = identity.map_err(|e| internal(&e))?;
        let computer = parts.profiles.read_computer().await;
        let computer = computer.map_err(|e| internal(&e))?;
        let changes = hp_fingerprint::outgrown(&identity, &computer);
        if !changes.is_empty() {
            // Sites have not seen a new profile yet, so it has nothing to lose.
            let is_new = card.last_launch_at.is_none();
            if is_new || wishes.on_computer_change == OnMismatch::Fit {
                identity = hp_fingerprint::grown_into(&identity, &computer);
                if !is_check {
                    let identities = parts.store.identities();
                    let grown = identities.replace(id, identity.clone(), ReplaceReason::Computer);
                    grown.await.map_err(|e| internal(&e))?;
                }
            } else if !is_check {
                return Err(LaunchProblem::Computer { changes });
            }
        }
        let accepted = parts.store.profiles().accepted_place(id).await;
        let accepted = accepted.map_err(|e| internal(&e))?;
        let accepted: Option<Accepted> =
            accepted.and_then(|accepted| serde_json::from_str(&accepted).ok());
        let accepted = accepted.as_ref();
        let way = parts.store.routes().get(card.route_id).await;
        let onion = matches!(way.map_err(|e| internal(&e))?.way, Way::Tor(_));
        let wish = match wishes.on_mismatch {
            // The address is another one at every start. Whoever chose Tor knows it.
            OnMismatch::Ask if onion => OnMismatch::Fit,
            wish => wish,
        };

        let listener_id = Uuid::new_v4();
        let mut ready = Ready {
            executable,
            browser_version,
            exit: None,
            place: None,
            monitor: computer.monitor.map(Monitor::css_size),
            datagrams: true,
            listener_id,
            onion,
            card,
            identity,
        };
        let Ready { card, identity, .. } = &ready;
        let seen = async {
            let report = parts.checks.for_launch(card.route_id, listener_id).await?;
            let place = gate::place_of(&report, &parts.places).await?;
            Ok::<_, LaunchProblem>((report, place))
        };
        // A check tells what sites see, whatever they make of it.
        let judged = |verdict| match verdict {
            Err(LaunchProblem::Geo(_)) if is_check => Ok(Verdict::Agrees),
            verdict => verdict,
        };
        let verdict = match seen.await {
            Ok((report, place)) => {
                let verdict = judged(gate::judge(card, identity, &place, accepted, wish))?;
                ready.place = Some(place);
                ready.exit = report.ip();
                // Datagrams that leave this computer past its VPN would show its real address.
                ready.datagrams = if is_direct {
                    report.datagrams == DatagramCheck::Yes
                } else {
                    report.datagrams.come_back()
                };
                verdict
            }
            // Nobody tells where this computer goes online from. Its own clock knows it well
            // enough, unless there is a VPN.
            Err(problem) if is_direct => {
                tracing::warn!(?problem, "the place of this computer is taken from Windows");
                let here = parts.profiles.here().await.map_err(|e| internal(&e))?;
                judged(gate::judge_by_clock(card, identity, here, accepted, wish))?
            }
            Err(problem) => return Err(problem),
        };
        match verdict {
            Verdict::Agrees => {}
            Verdict::Fit(geo) if is_check => ready.identity.geo = Some(geo),
            Verdict::Accept(_) if is_check => {}
            Verdict::Fit(geo) => {
                let fitted = parts.store.identities().fit(id, geo).await;
                ready.identity = fitted.map_err(|e| internal(&e))?;
            }
            Verdict::Accept(place) => {
                let place = serde_json::to_string(&place).map_err(|e| internal(&e))?;
                let noted = parts.store.profiles().accept_place(id, place).await;
                noted.map_err(|e| internal(&e))?;
            }
        }
        Ok(ready)
    }

    /// Writes what the browser reads and tells how to start it.
    async fn prepare(
        &self,
        ready: Ready,
        folder: PathBuf,
        entrance: &Entrance,
        is_driven: bool,
    ) -> Result<(SpawnSpec, Duration), LaunchProblem> {
        let parts = &self.inner.parts;
        let id = ready.card.id;
        let network = Network {
            port: entrance.record.port,
            datagrams: entrance.record.datagrams,
            exit: ready.exit,
            closed_ports: parts.network.ports(),
            onion: ready.onion,
            point: ready
                .place
                .as_ref()
                .and_then(|place| place.point)
                .map(|point| hp_fingerprint::around(point, &ready.identity.seed)),
        };
        let prepared = tokio::task::spawn_blocking(move || {
            let card = &ready.card;
            if card.kind == ProfileKind::Disposable && folder.exists() {
                std::fs::remove_dir_all(&folder)?;
            }
            let nothing = LaunchOptions::default();
            let launch = Launch {
                executable: &ready.executable,
                folder: &folder,
                identity: &ready.identity,
                options: if is_driven { &nothing } else { &card.launch },
                network: &network,
                monitor: ready.monitor,
                label: card.name.as_str(),
                is_driven,
            };
            Ok::<_, std::io::Error>((launch.prepare()?, launch.patience()))
        });
        let prepared = prepared.await.map_err(|e| {
            tracing::error!(profile = %id, error = %e, "cannot prepare a profile");
            LaunchProblem::Internal
        })?;
        prepared.map_err(|e| {
            tracing::error!(profile = %id, error = %e, "cannot write the files of a profile");
            LaunchProblem::Disk
        })
    }

    /// Until the browser has ended, by itself or because somebody wanted it to.
    async fn follow(
        &self,
        id: ProfileId,
        browser: &Browser,
        entrance: &Entrance,
        place: Option<&Place>,
        wishes: &Wishes,
    ) -> Result<(), LaunchProblem> {
        let internal = |e| {
            tracing::error!(profile = %id, error = %e, "cannot follow a browser");
            LaunchProblem::Internal
        };
        let by_itself = tokio::select! {
            code = browser.exited() => Some(code.map_err(internal)?),
            () = wishes.close.cancelled() => None,
            problem = entrance.lost() => {
                self.end(browser).await;
                return Err(problem);
            }
            () = self.stay_at(place, entrance) => None,
        };
        if by_itself.is_none() {
            self.set(id, SessionState::Closing { stuck: false });
            browser.ask_to_close();
            let patience = async {
                tokio::time::sleep(CLOSES_IN).await;
                self.set(id, SessionState::Closing { stuck: true });
                std::future::pending::<()>().await;
            };
            tokio::select! {
                code = browser.exited() => { code.map_err(internal)?; }
                () = wishes.force.cancelled() => browser.end(),
                () = patience => {}
            }
            browser.exited().await.map_err(internal)?;
        }
        browser.everybody_left().await;
        match by_itself {
            None | Some(0) => Ok(()),
            Some(code) => Err(LaunchProblem::Crashed { code }),
        }
    }

    /// Without a proxy sites see where this computer is. When its VPN breaks off, the pages wait
    /// until it goes online from the same place again. Does not end.
    async fn stay_at(&self, place: Option<&Place>, entrance: &Entrance) {
        let parts = &self.inner.parts;
        let seen_as = |place: &Place| {
            let Place {
                country,
                time_zone,
                network,
                ..
            } = place;
            (country.clone(), time_zone.clone(), network.clone())
        };
        loop {
            entrance.moved().await;
            let (since, listener_id) = (parts.clock.now_ms(), entrance.record.listener_id);
            let now = match parts.checks.exit_since(since, listener_id).await {
                Ok(report) => gate::place_of(&report, &parts.places).await,
                Err(problem) => Err(problem),
            };
            if let (Some(place), Ok(now)) = (place, now)
                && seen_as(place) == seen_as(&now)
            {
                entrance.reopen();
            }
            tokio::time::sleep(LOOKS_AGAIN_IN).await;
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
        // Somebody else works with the data: they are not ours to erase now.
        if ended != Err(LaunchProblem::InUse) {
            self.erase_disposable(id).await;
        }
        let was_open = {
            let mut entries = self.entries();
            let was_open = entries.get(&id).is_some_and(|entry| entry.record.is_some());
            match ended {
                Ok(()) => {
                    entries.remove(&id);
                }
                Err(problem) => {
                    tracing::warn!(profile = %id, ?problem, "a profile is not open");
                    if let Some(entry) = entries.get_mut(&id) {
                        entry.state = SessionState::Failed(problem);
                        entry.record = None;
                        entry.network = None;
                    }
                }
            }
            was_open
        };
        self.remember();
        self.tell();
        if was_open {
            self.note(id, false).await;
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

    fn entries(&self) -> MutexGuard<'_, HashMap<ProfileId, Entry>> {
        self.inner
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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

/// Whether a browser we do not follow works with the data of the profile. It would take our
/// command line for its own or ask the person a question.
fn is_taken(folder: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt as _;
    /// `ERROR_SHARING_VIOLATION`.
    const SHARING: i32 = 32;
    ["lockfile", "parent.lock"].iter().any(|name| {
        let lock = folder.join("browser").join(name);
        let opened = OpenOptions::new().read(true).share_mode(0).open(lock);
        opened.is_err_and(|e| e.raw_os_error() == Some(SHARING))
    })
}
