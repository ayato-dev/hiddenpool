//! The pages of open profiles in the hands of agents (06 §8): who may touch them now, which tab
//! each agent uses, and the commands themselves.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hp_automation::{Click, DriveError, Driver, Language, Tab};
use hp_domain::AgentId;
use hp_domain::command::pages::{
    DialogRespond, GivenBack, LONGEST_RESULT, LONGEST_TEXT, MOST_ELEMENTS, PageClick, PageDrag,
    PageEvaluate, PageEvaluateOutput, PageGo, PageGoOutput, PageHover, PageNavigate, PagePressKey,
    PageScreenshot, PageScroll, PageSelect, PageSelectOutput, PageSnapshot, PageText,
    PageTextOutput, PageType, PageWaitFor, Picture, Place, Position, TabActivate, TabClose,
    TabOpen, Unclear, What,
};
use hp_domain::command::{Ack, Caller};
use hp_domain::error::{ErrorCode, HasErrorCode};
use hp_domain::identity::PhoneView;
use hp_domain::page::{self, Condition, Dialog, Outcome, Snapshot, Stage, TabId, Target};
use hp_domain::session::Hold;
use hp_platform::process::Channel;
use hp_platform::sync::lock;
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until, timeout};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::sessions::{CookieWork, CookiesDone};

/// The first start of a browser reads fonts and builds caches.
const SPEAKS_IN: Duration = Duration::from_secs(90);
/// An agent that has not done anything for so long has gone.
const HOLDS_FOR: Duration = Duration::from_secs(300);
const USUAL_ELEMENTS: usize = 400;
const USUAL_TEXT: usize = 20_000;
/// Clients of agents break a call off after a minute.
const LONGEST_WAIT: u16 = 45;

/// Why a page could not be worked with. An agent reads these words.
#[derive(Debug, thiserror::Error)]
pub enum PagesError {
    #[error("the profile is not open: launch it with profile_launch")]
    NotOpen,
    #[error("the profile is still opening or already closing: look at session_list")]
    NotYet,
    #[error(
        "the profile was opened by a person in the usual mode, where agents cannot reach its \
         pages: ask them, stop it with profile_stop and launch it again"
    )]
    NotManaged,
    #[error("the person works with the profile now: wait with profile_wait_for_person")]
    WithPerson,
    #[error("the person has stopped this")]
    Stopped,
    #[error("another agent works with the profile now: {0}")]
    WithOther(String),
    #[error("there is no tab {0}: look at tab_list")]
    NoTab(TabId),
    #[error("your tab is closed: choose another one, look at tab_list")]
    TabGone,
    #[error("only http and https addresses can be opened")]
    Address,
    #[error(transparent)]
    Unclear(#[from] Unclear),
    #[error("tell what to do it to: ref, selector, or x with y")]
    NothingMeant,
    #[error("give exactly one of: text, text_gone, selector, selector_gone, url")]
    OneCondition,
    #[error("the answer is longer than {} KB: return less", LONGEST_RESULT >> 10)]
    TooLong,
    #[error(transparent)]
    Drive(#[from] DriveError),
}

impl HasErrorCode for PagesError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::NotOpen => ErrorCode::ProfileNotRunning,
            Self::NotYet => ErrorCode::Busy,
            Self::NotManaged => ErrorCode::ProfileNotManaged,
            Self::WithPerson => ErrorCode::ProfileWithPerson,
            Self::Stopped => ErrorCode::Cancelled,
            Self::WithOther(_) => ErrorCode::ProfileWithOtherAgent,
            Self::NoTab(_) | Self::TabGone | Self::Drive(DriveError::Closed) => {
                ErrorCode::TabNotFound
            }
            Self::Address | Self::Unclear(_) | Self::NothingMeant | Self::OneCondition => {
                ErrorCode::ValidationError
            }
            Self::Drive(DriveError::Silent(_)) => ErrorCode::Timeout,
            Self::TooLong | Self::Drive(_) => ErrorCode::PageProblem,
        }
    }
}

/// Whoever sends commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worker {
    /// `None`: the person, through the window or the command line.
    agent: Option<AgentId>,
    /// As a person knows it.
    name: String,
}

impl Worker {
    pub fn of(caller: &Caller) -> Self {
        let (agent, name) = match caller {
            Caller::Mcp { agent_id, name } => (Some(*agent_id), name.as_str()),
            Caller::Cli => (None, "hiddenpool cli"),
            Caller::Ui | Caller::System => (None, "HiddenPool"),
        };
        Self {
            agent,
            name: name.to_owned(),
        }
    }
}

#[derive(Debug, Clone)]
enum Holder {
    Nobody,
    Agent { worker: Worker, until: Instant },
    Person { reason: Option<String> },
}

impl Holder {
    /// Refuses while the person has the profile. Another agent is in the way of changes only.
    fn admit(&self, worker: &Worker, is_change: bool) -> Result<(), PagesError> {
        match self {
            Self::Person { .. } => Err(PagesError::WithPerson),
            Self::Agent {
                worker: other,
                until,
            } if is_change && other != worker && *until > Instant::now() => {
                Err(PagesError::WithOther(other.name.clone()))
            }
            _ => Ok(()),
        }
    }

    /// Gives the profile to the worker until then, unless it is somebody else's. Answers whether
    /// it was not the worker's before.
    fn give(&mut self, to: &Worker, until: Instant) -> Result<bool, PagesError> {
        self.admit(to, true)?;
        let is_new = !matches!(self, Self::Agent { worker, until }
            if worker == to && *until > Instant::now());
        *self = Self::Agent {
            worker: to.clone(),
            until,
        };
        Ok(is_new)
    }
}

/// The pages of one open profile.
#[derive(Debug)]
pub struct Pages {
    driver: Driver,
    holder: watch::Sender<Holder>,
    /// Breaks off whatever an agent is doing now.
    stop: Mutex<CancellationToken>,
    /// The tab each of them uses.
    current: Mutex<HashMap<Option<AgentId>, TabId>>,
}

impl Pages {
    /// See [`Driver::connect`].
    pub async fn connect(
        channel: Channel,
        language: Language,
        phone: Option<PhoneView>,
    ) -> Result<Self, DriveError> {
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).map_err(|_| DriveError::Nonsense("no randomness"))?;
        let driver = Driver::connect(channel, language, phone, seed, SPEAKS_IN).await?;
        Ok(Self {
            driver,
            holder: watch::Sender::new(Holder::Nobody),
            stop: Mutex::default(),
            current: Mutex::default(),
        })
    }

    /// Opens the first pages of a browser that could not be told them at its start.
    pub async fn begin_with(&self, addresses: &[String]) {
        if let Err(error) = self.driver.begin_with(addresses).await {
            tracing::warn!(%error, "not all of the first pages are open");
        }
    }

    pub fn hold(&self) -> Hold {
        match &*self.holder.borrow() {
            Holder::Agent { worker, until } if *until > Instant::now() => Hold::Agent {
                name: worker.name.clone(),
            },
            Holder::Nobody | Holder::Agent { .. } => Hold::Nobody,
            Holder::Person { reason } => Hold::Person {
                reason: reason.clone(),
            },
        }
    }

    /// The person takes the profile, or an agent hands it over. Whatever an agent is doing is
    /// broken off.
    pub fn take(&self, reason: Option<String>) {
        self.holder.send_replace(Holder::Person { reason });
        let mut stop = lock(&self.stop);
        stop.cancel();
        *stop = CancellationToken::new();
    }

    pub fn give_back(&self) {
        self.holder.send_replace(Holder::Nobody);
    }

    /// Agents may not work any more. A person who holds the profile keeps it.
    pub fn dismiss(&self, agent: Option<AgentId>) {
        let is_theirs = |holder: &Holder| match holder {
            Holder::Agent { worker, .. } => agent.is_none() || worker.agent == agent,
            Holder::Nobody | Holder::Person { .. } => false,
        };
        let dismissed = self.holder.send_if_modified(|holder| {
            let is_theirs = is_theirs(holder);
            if is_theirs {
                *holder = Holder::Nobody;
            }
            is_theirs
        });
        if dismissed || agent.is_none() {
            let mut stop = lock(&self.stop);
            stop.cancel();
            *stop = CancellationToken::new();
        }
    }

    pub async fn until_given_back(&self, patience: Duration) -> GivenBack {
        let mut holder = self.holder.subscribe();
        let is_free = |holder: &Holder| !matches!(holder, Holder::Person { .. });
        let waited = timeout(patience, holder.wait_for(is_free)).await;
        GivenBack {
            given_back: waited.is_ok(),
        }
    }

    /// Does the `work` for an agent, unless somebody else has the profile. `changed` hears when
    /// it gets another holder.
    async fn work<T>(
        &self,
        worker: &Worker,
        is_change: bool,
        changed: &(impl Fn() + Clone + Send + 'static),
        work: impl Future<Output = Result<T, PagesError>>,
    ) -> Result<T, PagesError> {
        let stop = lock(&self.stop).clone();
        if is_change {
            self.hold_for(worker, changed)?;
        } else {
            self.holder.borrow().admit(worker, false)?;
        }
        let done = tokio::select! {
            biased;
            () = stop.cancelled() => return Err(match self.hold() {
                Hold::Person { .. } => PagesError::WithPerson,
                _ => PagesError::Stopped,
            }),
            done = work => done,
        };
        if is_change {
            // It may be somebody else's by now, and stays so. The work is done all the same.
            let _ = self.hold_for(worker, changed);
        }
        done
    }

    /// Holds the profile for the worker from now on, unless it is somebody else's, and tells
    /// when it has lapsed.
    fn hold_for(
        &self,
        worker: &Worker,
        changed: &(impl Fn() + Clone + Send + 'static),
    ) -> Result<(), PagesError> {
        let until = Instant::now() + HOLDS_FOR;
        let mut given = Ok(false);
        self.holder.send_if_modified(|holder| {
            given = holder.give(worker, until);
            given.is_ok()
        });
        if !given? {
            return Ok(());
        }
        changed();
        let (mut holder, changed) = (self.holder.subscribe(), changed.clone());
        tokio::spawn(async move {
            loop {
                let Holder::Agent { until, .. } = *holder.borrow_and_update() else {
                    return;
                };
                if until <= Instant::now() {
                    return changed();
                }
                tokio::select! {
                    () = sleep_until(until) => {}
                    // Prolonged, taken, or the browser has closed.
                    told = holder.changed() => if told.is_err() { return },
                }
            }
        });
        Ok(())
    }

    /// The tab that is meant, and from now on the one the worker uses.
    async fn tab(&self, worker: &Worker, wanted: Option<TabId>) -> Result<Arc<Tab>, PagesError> {
        let current = || lock(&self.current).get(&worker.agent).copied();
        let tab = match (wanted, current()) {
            (Some(wanted), _) => self.driver.tab(wanted).ok_or(PagesError::NoTab(wanted))?,
            // Not another one: an agent must not act where it has not meant to.
            (None, Some(current)) => self.driver.tab(current).ok_or(PagesError::TabGone)?,
            (None, None) => self.front().await?,
        };
        self.use_tab(worker, tab.id());
        Ok(tab)
    }

    /// Which site the worker is about to touch, as far as that is known without asking.
    pub fn site(&self, worker: &Worker, wanted: Option<TabId>) -> Option<String> {
        let wanted = wanted.or_else(|| lock(&self.current).get(&worker.agent).copied());
        let tab = match wanted {
            Some(wanted) => self.driver.tab(wanted),
            None => self.driver.tabs().into_iter().next(),
        };
        tab.map(|tab| site(&tab.address()))
    }

    fn use_tab(&self, worker: &Worker, tab: TabId) {
        lock(&self.current).insert(worker.agent, tab);
    }

    async fn front(&self) -> Result<Arc<Tab>, PagesError> {
        let tabs = self.driver.tabs();
        for tab in &tabs {
            if tab.about().await.is_active {
                return Ok(Arc::clone(tab));
            }
        }
        match tabs.into_iter().next() {
            Some(tab) => Ok(tab),
            None => Ok(self.driver.first_tab().await?),
        }
    }
}

/// A command on its way to a page: who has sent it and to which browser.
pub struct Task<C> {
    pub pages: Arc<Pages>,
    pub worker: Worker,
    /// Hears when somebody else holds the profile.
    pub changed: C,
}

impl<C: Fn() + Clone + Send + 'static> Task<C> {
    async fn read<T>(
        &self,
        work: impl Future<Output = Result<T, PagesError>>,
    ) -> Result<T, PagesError> {
        let Self {
            pages,
            worker,
            changed,
        } = self;
        pages.work(worker, false, changed, work).await
    }

    async fn write<T>(
        &self,
        work: impl Future<Output = Result<T, PagesError>>,
    ) -> Result<T, PagesError> {
        let Self {
            pages,
            worker,
            changed,
        } = self;
        pages.work(worker, true, changed, work).await
    }

    async fn at(&self, place: Place) -> Result<Arc<Tab>, PagesError> {
        self.pages.tab(&self.worker, place.tab_id).await
    }

    pub async fn tabs(&self) -> Result<Vec<page::Tab>, PagesError> {
        self.read(async {
            let driver = &self.pages.driver;
            // A browser always has one, but it may not be there yet.
            driver.first_tab().await?;
            let mut told = Vec::new();
            for tab in driver.tabs() {
                told.push(tab.about().await);
            }
            Ok(told)
        })
        .await
    }

    /// The person need not ask anybody: what the agent does goes on meanwhile.
    pub async fn cookies(&self, work: CookieWork) -> Result<CookiesDone, PagesError> {
        let done = async { Ok(work.run(&self.pages.driver).await?) };
        if self.worker.agent.is_none() {
            done.await
        } else if work.is_read() {
            self.read(done).await
        } else {
            self.write(done).await
        }
    }

    pub async fn open_tab(&self, request: TabOpen) -> Result<page::Tab, PagesError> {
        let address = request.url.as_deref().map(address).transpose()?;
        self.write(async {
            let tab = self.pages.driver.open().await?;
            self.pages.use_tab(&self.worker, tab.id());
            if let Some(address) = address {
                tab.go(&address, Stage::Loaded, seconds(None, 30, 120))
                    .await?;
            }
            Ok(tab.about().await)
        })
        .await
    }

    pub async fn activate_tab(&self, request: TabActivate) -> Result<page::Tab, PagesError> {
        self.write(async {
            let tab = self.pages.tab(&self.worker, Some(request.tab_id)).await?;
            tab.come_forward().await?;
            Ok(tab.about().await)
        })
        .await
    }

    pub async fn close_tab(&self, request: TabClose) -> Result<Ack, PagesError> {
        self.write(async {
            let tab = self.pages.driver.tab(request.tab_id);
            tab.ok_or(PagesError::NoTab(request.tab_id))?
                .close()
                .await?;
            Ok(Ack {})
        })
        .await
    }

    pub async fn navigate(&self, request: PageNavigate) -> Result<page::Tab, PagesError> {
        let address = address(&request.url)?;
        let patience = seconds(request.timeout_s, 30, 120);
        self.write(async {
            let tab = self.at(request.place).await?;
            tab.go(&address, request.wait_until, patience).await?;
            Ok(tab.about().await)
        })
        .await
    }

    pub async fn go(&self, request: PageGo) -> Result<PageGoOutput, PagesError> {
        self.write(async {
            let tab = self.at(request.place).await?;
            let patience = seconds(None, 30, 120);
            let moved = tab
                .travel(request.direction, Stage::Loaded, patience)
                .await?;
            Ok(PageGoOutput {
                moved,
                tab: tab.about().await,
            })
        })
        .await
    }

    pub async fn snapshot(&self, request: PageSnapshot) -> Result<Snapshot, PagesError> {
        let limit = request.limit.unwrap_or(USUAL_ELEMENTS);
        self.read(async {
            let tab = self.at(request.place).await?;
            Ok(tab
                .snapshot(request.full, limit.clamp(1, MOST_ELEMENTS))
                .await?)
        })
        .await
    }

    pub async fn text(&self, request: PageText) -> Result<PageTextOutput, PagesError> {
        let limit = request.limit.unwrap_or(USUAL_TEXT).clamp(1, LONGEST_TEXT);
        self.read(async {
            let tab = self.at(request.place).await?;
            let whole = tab.text().await?;
            let total = whole.chars().count();
            let end = request.offset.saturating_add(limit);
            Ok(PageTextOutput {
                url: tab.address(),
                text: whole.chars().skip(request.offset).take(limit).collect(),
                total,
                next: (end < total).then_some(end),
            })
        })
        .await
    }

    pub async fn picture(&self, request: PageScreenshot) -> Result<Picture, PagesError> {
        let widest = request.max_width.unwrap_or(1280).clamp(200, 2560);
        self.read(async {
            let picture = self.at(request.place).await?.picture(widest).await?;
            Ok(Picture {
                mime: "image/jpeg".to_owned(),
                data: STANDARD.encode(picture),
            })
        })
        .await
    }

    pub async fn click(&self, request: PageClick) -> Result<Outcome, PagesError> {
        let target = wanted(&request.what)?;
        let click = Click {
            button: request.button,
            count: request.count.unwrap_or(1).clamp(1, 3),
            held: request.modifiers,
        };
        self.write(async { Ok(self.at(request.place).await?.click(&target, &click).await?) })
            .await
    }

    pub async fn write_text(&self, request: PageType) -> Result<Outcome, PagesError> {
        let target = request.what.target()?;
        self.write(async {
            let tab = self.at(request.place).await?;
            let written = tab.write(
                target.as_ref(),
                &request.text,
                request.clear,
                request.submit,
            );
            Ok(written.await?)
        })
        .await
    }

    pub async fn press(&self, request: PagePressKey) -> Result<Outcome, PagesError> {
        let times = request.repeat.unwrap_or(1).clamp(1, 50);
        self.write(async {
            let tab = self.at(request.place).await?;
            Ok(tab.press(&request.keys, times).await?)
        })
        .await
    }

    pub async fn select(&self, request: PageSelect) -> Result<PageSelectOutput, PagesError> {
        let target = wanted(&request.what)?;
        self.write(async {
            let tab = self.at(request.place).await?;
            let (outcome, chosen) = tab.choose(&target, &request.options).await?;
            Ok(PageSelectOutput { chosen, outcome })
        })
        .await
    }

    pub async fn hover(&self, request: PageHover) -> Result<Outcome, PagesError> {
        let target = wanted(&request.what)?;
        self.write(async { Ok(self.at(request.place).await?.hover(&target).await?) })
            .await
    }

    pub async fn scroll(&self, request: PageScroll) -> Result<Position, PagesError> {
        let scroll = request.scroll()?;
        self.write(async {
            let view = self.at(request.place).await?.scroll(&scroll).await?;
            Ok(Position {
                top: view.top,
                window: view.height,
                page: view.whole,
            })
        })
        .await
    }

    pub async fn drag(&self, request: PageDrag) -> Result<Outcome, PagesError> {
        let (from, to) = (wanted(&request.from)?, wanted(&request.to)?);
        self.write(async { Ok(self.at(request.place).await?.drag(&from, &to).await?) })
            .await
    }

    pub async fn wait_for(&self, request: PageWaitFor) -> Result<page::Tab, PagesError> {
        let conditions = [
            request.text.map(Condition::Text),
            request.text_gone.map(Condition::NoText),
            request.selector.map(Condition::Seen),
            request.selector_gone.map(Condition::NotSeen),
            request.url.map(Condition::Address),
        ];
        let mut conditions = conditions.into_iter().flatten();
        let (Some(condition), None) = (conditions.next(), conditions.next()) else {
            return Err(PagesError::OneCondition);
        };
        let patience = seconds(request.timeout_s, 10, LONGEST_WAIT);
        self.read(async {
            let tab = self.at(request.place).await?;
            tab.wait(&condition, patience).await?;
            Ok(tab.about().await)
        })
        .await
    }

    pub async fn respond(&self, request: DialogRespond) -> Result<Dialog, PagesError> {
        self.write(async {
            let tab = self.at(request.place).await?;
            Ok(tab.answer(request.accept, request.text.as_deref()).await?)
        })
        .await
    }

    pub async fn evaluate(&self, request: PageEvaluate) -> Result<PageEvaluateOutput, PagesError> {
        let patience = seconds(request.timeout_s, 10, 30);
        let script = format!(
            "(async () => {{\n{}\n}})().then((value) => value ?? null)",
            request.script
        );
        self.write(async {
            let tab = self.at(request.place).await?;
            let result = tab.evaluate(&script, patience).await?;
            if result.to_string().len() > LONGEST_RESULT {
                return Err(PagesError::TooLong);
            }
            Ok(PageEvaluateOutput { result })
        })
        .await
    }

    /// The agent asks the person to go on.
    pub async fn hand_over(&self, reason: String) -> Result<Ack, PagesError> {
        self.write(async { Ok(()) }).await?;
        self.pages.take(Some(reason));
        (self.changed)();
        Ok(Ack {})
    }
}

/// How long an agent may wait in one call.
pub fn patience(timeout_s: Option<u16>) -> Duration {
    seconds(timeout_s, LONGEST_WAIT, LONGEST_WAIT)
}

fn seconds(wanted: Option<u16>, usual: u16, most: u16) -> Duration {
    Duration::from_secs(wanted.unwrap_or(usual).clamp(1, most).into())
}

fn wanted(what: &What) -> Result<Target, PagesError> {
    what.target()?.ok_or(PagesError::NothingMeant)
}

/// `example.com/a` too, as people write it.
fn parsed(address: &str) -> Result<Url, url::ParseError> {
    if address.contains("://") {
        Url::parse(address)
    } else {
        Url::parse(&format!("https://{address}"))
    }
}

/// Neither files of this computer nor the pages of the browser itself.
fn address(wanted: &str) -> Result<String, PagesError> {
    let wanted = wanted.trim();
    if wanted == "about:blank" {
        return Ok(wanted.to_owned());
    }
    let parsed = parsed(wanted).map_err(|_| PagesError::Address)?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(PagesError::Address);
    }
    Ok(parsed.into())
}

/// `https://shop.example`: who, but neither what nor with which password.
pub fn site(address: &str) -> String {
    let Ok(url) = parsed(address).or_else(|_| Url::parse(address)) else {
        return String::new();
    };
    let origin = url.origin();
    match url.host_str() {
        _ if origin.is_tuple() => origin.ascii_serialization(),
        Some(host) => format!("{}://{host}", url.scheme()),
        None if url.scheme() == "about" => format!("about:{}", url.path()),
        None => format!("{}:", url.scheme()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(name: &str) -> Worker {
        Worker::of(&Caller::Mcp {
            agent_id: AgentId::new(),
            name: name.to_owned(),
        })
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_takes_a_profile_from_another_agent() {
        let (claude, cursor) = (agent("Claude"), agent("Cursor"));
        let mut holder = Holder::Nobody;
        let mut give = |to: &Worker| holder.give(to, Instant::now() + HOLDS_FOR);
        assert!(give(&claude).unwrap());
        assert!(!give(&claude).unwrap());
        assert!(matches!(give(&cursor), Err(PagesError::WithOther(_))));
        // The work of the first has taken longer than it holds the profile.
        tokio::time::advance(HOLDS_FOR).await;
        assert!(give(&cursor).unwrap());
        assert!(matches!(give(&claude), Err(PagesError::WithOther(_))));
    }

    #[test]
    fn only_sites_are_opened() {
        assert_eq!(address("example.com/a").unwrap(), "https://example.com/a");
        assert_eq!(address(" http://a.example ").unwrap(), "http://a.example/");
        for wrong in [
            "file:///C:/x",
            "chrome://settings",
            "javascript:alert(1)",
            "",
            "ftp://a",
        ] {
            assert!(address(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_site_is_told_without_what_opens_it() {
        for (address, wanted) in [
            (
                "https://shop.example/cart?user=ada#1",
                "https://shop.example",
            ),
            ("https://ada:hunter2@shop.example/", "https://shop.example"),
            (
                "ada:hunter2@shop.example:8443/x",
                "https://shop.example:8443",
            ),
            ("http://127.0.0.1:80/x", "http://127.0.0.1"),
            ("blob:https://shop.example/0194", "https://shop.example"),
            ("chrome://settings/passwords", "chrome://settings"),
            ("about:blank", "about:blank"),
            ("data:text/html,secret", "data:"),
            ("file:///C:/Users/ada/x", "file:"),
            ("", ""),
        ] {
            assert_eq!(site(address), wanted, "{address}");
        }
    }
}
