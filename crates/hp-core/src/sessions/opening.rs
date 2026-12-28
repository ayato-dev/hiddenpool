//! From the queue to the window of a browser, stage by stage, and the browsers nobody sees.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::FutureExt as _;
use futures::future::FusedFuture as _;
use hp_automation::{DriveError, Driver, Language};
use hp_domain::extension::Family;
use hp_domain::identity::Machine;
use hp_domain::profile::LaunchMode;
use hp_domain::session::{Hold, LaunchProblem, SealProblem, SessionState};
use hp_domain::{ProfileId, RouteId};
use hp_engines::Hands;
use hp_platform::memory::Keeper;
use hp_platform::process::{Channel, Child, SpawnError, SpawnSpec, spawn, spawn_with_channel};
use tokio::sync::{Semaphore, SemaphorePermit, oneshot};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;

use super::browser::{Browser, LOOK_EVERY};
use super::guard::Seen;
use super::ready::{Prepared, Ready, Stays, internal};
use super::{CLOSES_IN, SessionsService, Wishes};
use crate::network::Entrance;
use crate::pages::{Pages, SPEAKS_IN};
use crate::run_state::SessionRecord;

/// What was found out about the way and the computer may be another thing by the time a browser can
/// start.
const STAYS_TRUE_FOR: Duration = Duration::from_secs(15);
/// The last words of a browser may come after its end.
const LAST_WORDS_IN: Duration = Duration::from_secs(1);
/// `STATUS_INVALID_IMAGE_HASH`: Windows does not trust a file of the browser.
const UNTRUSTED: u32 = 0xC000_0428;
/// The person has changed their mind. Nobody is told of it as of a problem.
pub(super) const STOPPED: LaunchProblem = LaunchProblem::NotOpened(SealProblem::Stopped);

/// An open browser and the way it goes online by.
pub(super) struct Opened {
    browser: Browser,
    entrance: Entrance,
    seen: Seen,
}

impl Wishes {
    /// Waits for what may be dropped at any moment, until the person has changed their mind.
    pub(super) async fn unless_closed<T>(
        &self,
        work: impl Future<Output = Result<T, LaunchProblem>>,
    ) -> Result<T, LaunchProblem> {
        let done = self.close.run_until_cancelled(work).await;
        done.unwrap_or(Err(STOPPED))
    }
}

impl SessionsService {
    /// From the queue to the end of the browser.
    pub(super) async fn open(&self, id: ProfileId) -> Result<(), LaunchProblem> {
        let wishes = self.wishes(id);
        // Between two browsers nobody has the files open, and those in memory would go.
        let folder = self.inner.parts.folders.path(id);
        let _files = if wishes.goes_on {
            Keeper::over(&folder).await
        } else {
            None
        };
        if wishes.awaits_browser {
            wishes
                .unless_closed(self.await_browser(id, &wishes))
                .await?;
        }
        let opened = self.bring_up(id).await;
        #[cfg(target_os = "macos")]
        let opened = self.or_as_installed(id, opened).await;
        let Opened {
            browser,
            entrance,
            seen,
        } = opened?;
        let since = self.inner.parts.clock.now_ms();
        self.set(id, SessionState::Running { since });
        self.note(id, true).await;
        let guard = self.guard(id, &entrance, &seen, false);
        self.follow(id, &browser, &entrance, guard, &wishes).await
    }

    /// Gets everything ready and starts the browser.
    pub(super) async fn bring_up(&self, id: ProfileId) -> Result<Opened, LaunchProblem> {
        loop {
            // Somebody may choose another way for it until its browser starts.
            let wishes = self.wishes(id);
            self.set(id, SessionState::Starting);
            let ready = wishes.unless_closed(self.get_ready(id, &wishes)).await?;
            let found_out = Instant::now();
            let _slot = wishes.unless_closed(self.slot(id)).await?;
            if found_out.elapsed() > STAYS_TRUE_FOR {
                continue;
            }
            if let Some(opened) = self.start(id, ready, &wishes).await? {
                return Ok(opened);
            }
        }
    }

    /// Whether the profile is to go another way by now than this one.
    async fn goes_elsewhere(
        &self,
        id: ProfileId,
        route_id: RouteId,
    ) -> Result<bool, LaunchProblem> {
        let card = self.inner.parts.store.profiles().get(id).await;
        let own = card.map_err(internal(id))?.route_id;
        Ok(self.wishes(id).way.unwrap_or(own) != route_id)
    }

    /// Only a few browsers start at once. Nobody waits here for the proxy of another profile.
    async fn slot(&self, id: ProfileId) -> Result<SemaphorePermit<'_>, LaunchProblem> {
        let limits = self.inner.parts.settings.view().await.file.limits;
        let slots = || async { Semaphore::new(limits.parallel_launches as usize) };
        let slots = self.inner.slots.get_or_init(slots).await;
        if let Ok(slot) = slots.try_acquire() {
            return Ok(slot);
        }
        self.set(id, SessionState::Queued);
        let slot = slots.acquire().await.map_err(internal(id))?;
        self.set(id, SessionState::Starting);
        Ok(slot)
    }

    /// Everything a browser needs before it starts, but its network.
    pub(super) async fn get_ready(
        &self,
        id: ProfileId,
        wishes: &Wishes,
    ) -> Result<Ready, LaunchProblem> {
        let parts = &self.inner.parts;
        let unsealing = |done, whole| SessionState::Unsealing { done, whole };
        let close = wishes.close.clone();
        let hears = self.hears(id, unsealing, move || !close.is_cancelled());
        // The largest part of a session: it lies by itself instead of within every other.
        let ready = Box::pin(parts.make_ready(id, wishes, hears)).await?;
        self.set(id, SessionState::Starting);
        Ok(ready)
    }

    /// Starts the browser and waits until the person can work in it. Whoever drops this leaves
    /// files half written and a browser nobody follows. `None`: the way it was to go is another one
    /// by now, and no site has seen anything yet.
    async fn start(
        &self,
        id: ProfileId,
        ready: Ready,
        wishes: &Wishes,
    ) -> Result<Option<Opened>, LaunchProblem> {
        let parts = &self.inner.parts;
        // It must not run a moment without its network.
        let entrance = wishes.unless_closed(parts.entrance(&ready)).await?;
        self.connect(id, &entrance);
        let surroundings = &ready.surroundings;
        let seen = Seen {
            ip: surroundings.exit,
            is_told: surroundings.told_to_calls().is_some()
                && Family::of(&ready.card.engine) == Family::Chromium,
            place: surroundings.place.clone(),
            own: hp_platform::net::way_out(),
            is_near: surroundings.is_near,
            is_changing: surroundings.stays == Stays::OneConnection,
        };
        let hands = match wishes.launch_mode.unwrap_or(ready.card.launch_mode) {
            LaunchMode::Normal => Hands::Person,
            LaunchMode::Managed => Hands::Both,
        };
        let language = language(&ready.identity.machine);
        #[cfg(target_os = "macos")]
        let ready = self.put_into_dock(ready, wishes).await;
        let prepared = parts.prepare(ready, parts.folders.path(id), &entrance, hands);
        let Prepared {
            spec,
            keeper,
            patience,
            has_channel,
            phone,
        } = prepared.await?;
        if self.goes_elsewhere(id, entrance.record.route_id).await? {
            return Ok(None);
        }
        if wishes.close.is_cancelled() {
            return Err(STOPPED);
        }
        parts.seals.touched(id);
        let (child, channel) = born(id, spec, has_channel).await?;
        let (browser, refused) = Browser::started(child, keeper, self.inner.windows.clone());
        let browser = browser.unseen(parts.are_unseen);
        entrance.hold(browser.identity());
        #[cfg(windows)]
        self.put_into_taskbar(id, browser.identity());
        // One with a channel does not outlive this program.
        if channel.is_none() {
            self.remember_browser(id, &browser, &entrance, &seen);
        }
        let (view, first_pages) = phone.unzip();
        // It may open its window only after it has been spoken to.
        let speaks = channel.map(|channel| {
            let speaks = tokio::spawn(Pages::connect(channel, language, view));
            AbortOnDropHandle::new(speaks)
        });
        let works = async {
            until_open(&browser, refused, patience, wishes).await?;
            match speaks {
                Some(speaks) => until_it_listens(id, speaks, wishes).await,
                None => Ok(None),
            }
        };
        let pages = match works.await {
            Ok(pages) => pages,
            Err(problem) => {
                #[cfg(target_os = "macos")]
                if problem == LaunchProblem::NoWindow && browser.identity().find().is_some() {
                    self.waits_in_vain(id);
                }
                // Without a window there is nothing a person could lose.
                browser.end().await;
                browser.has_its_files()?;
                return Err(problem);
            }
        };
        if let (Some(pages), Some(addresses)) = (&pages, first_pages) {
            let pages = Arc::clone(pages);
            // A slow site must not keep the profile "opening".
            tokio::spawn(async move { pages.begin_with(&addresses).await });
        }
        if let Some(entry) = self.entries().get_mut(&id) {
            if hands.has_channel() {
                entry.pages = pages;
            } else {
                entry.dresser = pages;
            }
        }
        Ok(Some(Opened {
            browser,
            entrance,
            seen,
        }))
    }

    /// After a crash the next start must not take its data away from the browser, even if there is
    /// no window yet.
    fn remember_browser(&self, id: ProfileId, browser: &Browser, entrance: &Entrance, seen: &Seen) {
        let record = SessionRecord {
            profile_id: id,
            process: browser.identity().clone(),
            since: self.inner.parts.clock.now_ms(),
            entrance: entrance.record,
            in_memory: browser.is_in_memory(),
            seen: seen.clone(),
        };
        if let Some(entry) = self.entries().get_mut(&id) {
            entry.record = Some(record);
        }
        self.remember();
    }

    /// Does the `work` in a browser nobody sees. Its data are in the `folder`.
    pub(super) async fn unseen<W, T>(
        &self,
        ready: Ready,
        entrance: Entrance,
        folder: PathBuf,
        close: &CancellationToken,
        work: impl FnOnce(Driver) -> W + Send,
    ) -> Result<T, LaunchProblem>
    where
        W: Future<Output = Result<T, DriveError>> + Send,
    {
        let (id, parts) = (ready.card.id, &self.inner.parts);
        let language = language(&ready.identity.machine);
        let prepared = parts.prepare(ready, folder, &entrance, Hands::Ours);
        let Prepared {
            spec,
            keeper,
            phone,
            ..
        } = prepared.await?;
        let view = phone.map(|(view, _)| view);
        let started = spawn_with_channel(spec).await;
        let (child, channel) = started.map_err(|error| start_problem(id, &error))?;
        let (browser, refused) = Browser::started(child, keeper, self.inner.windows.clone());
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
            () = close.cancelled() => Err(STOPPED),
            () = browser.stay_aside() => Err(LaunchProblem::Internal),
        };
        // It has been asked to close, or its channel is gone, and it closes for that too.
        let _ = tokio::time::timeout(CLOSES_IN, browser.exited()).await;
        browser.end().await;
        done
    }
}

/// What a browser speaks through a channel.
fn language(machine: &Machine) -> Language {
    match machine {
        Machine::AliasMode { .. } => Language::Cdp,
        Machine::Camoucat { .. } => Language::Juggler,
    }
}

/// Starts the program of a browser, with a channel if it has one.
async fn born(
    id: ProfileId,
    spec: SpawnSpec,
    has_channel: bool,
) -> Result<(Child, Option<Channel>), LaunchProblem> {
    let born = if has_channel {
        let born = spawn_with_channel(spec).await;
        born.map(|(child, channel)| (child, Some(channel)))
    } else {
        spawn(spec, true).await.map(|child| (child, None))
    };
    born.map_err(|error| start_problem(id, &error))
}

fn start_problem(id: ProfileId, error: &SpawnError) -> LaunchProblem {
    tracing::warn!(profile = %id, %error, "a browser does not start");
    match error {
        SpawnError::NotFound => LaunchProblem::Damaged,
        SpawnError::Blocked => LaunchProblem::Blocked,
        SpawnError::Other(_) => LaunchProblem::Internal,
    }
}

/// Waits for the first window.
async fn until_open(
    browser: &Browser,
    refused: oneshot::Receiver<String>,
    patience: Duration,
    wishes: &Wishes,
) -> Result<(), LaunchProblem> {
    // The browser may close its output long before its window appears.
    let mut refused = refused.fuse();
    let window = async {
        while !browser.has_window().await {
            tokio::time::sleep(LOOK_EVERY).await;
        }
    };
    let code = tokio::select! {
        biased;
        Ok(reason) = &mut refused => return Err(LaunchProblem::Refused { reason }),
        code = browser.exited() => code,
        () = window => return Ok(()),
        () = wishes.close.cancelled() => return Err(STOPPED),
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

/// Waits for the pages of a browser with a window. `None`: the person closes it already, and it
/// goes the way of every open one.
async fn until_it_listens(
    id: ProfileId,
    speaks: AbortOnDropHandle<Result<Pages, DriveError>>,
    wishes: &Wishes,
) -> Result<Option<Arc<Pages>>, LaunchProblem> {
    match wishes.close.run_until_cancelled(speaks).await {
        None => Ok(None),
        Some(Ok(Ok(pages))) => {
            // What the person has taken stays with them.
            if let Some(Hold::Person { reason }) = &wishes.hold {
                pages.take(reason.clone());
            }
            Ok(Some(Arc::new(pages)))
        }
        Some(silent) => {
            tracing::warn!(profile = %id, ?silent, "a browser does not listen");
            Err(LaunchProblem::Silent)
        }
    }
}
