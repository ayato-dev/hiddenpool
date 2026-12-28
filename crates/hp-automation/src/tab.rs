//! A tab: what is known of it and what can be seen in it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hp_domain::page::{
    Condition, Dialog, DialogKind, ElementId, Named, Point, Snapshot, Stage, TabId, Travel, site,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, watch};
use tokio::time::{sleep, timeout};

use crate::hand::Hand;
use crate::link::{Frame, Link};
use crate::picture::Picture;
use crate::{ANSWERS_IN, DriveError, EMPTY, picture};

const PAGE: &str = include_str!("page.js");
/// How often a page is asked whether it has got there.
const LOOK_EVERY: Duration = Duration::from_millis(150);
/// A tab that is asked for its title only.
const GLANCES_IN: Duration = Duration::from_secs(2);
/// Advertisements put dozens of frames on a page.
const MOST_FRAMES: usize = 20;
/// A frame smaller than this shows nothing to a person.
const SMALLEST_FRAME: f64 = 8.;

/// What the browser tells of a tab by itself.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub address: String,
    /// Grows with every document.
    pub documents: u64,
    pub stage: Stage,
    /// Another document has been asked for.
    pub is_moving: bool,
    /// Why the last one did not come.
    pub failure: Option<String>,
    pub dialog: Option<Dialog>,
    pub is_closed: bool,
}

impl State {
    pub fn begin(&mut self, address: &str) {
        address.clone_into(&mut self.address);
        self.documents += 1;
        self.stage = Stage::Begun;
        self.is_moving = false;
    }

    /// The page asks something. Both browsers tell it in the same words.
    pub fn ask(&mut self, params: &Value) {
        self.dialog = Some(Dialog {
            kind: match params["type"].as_str() {
                Some("confirm") => DialogKind::Confirm,
                Some("prompt") => DialogKind::Prompt,
                Some("beforeunload") => DialogKind::BeforeUnload,
                _ => DialogKind::Alert,
            },
            message: params["message"].as_str().unwrap_or_default().to_owned(),
        });
    }
}

/// The window of a page.
#[derive(Debug, Clone, Deserialize)]
pub struct View {
    pub width: f64,
    pub height: f64,
    /// How far it is scrolled.
    pub left: f64,
    pub top: f64,
    /// The height of everything there is.
    pub whole: f64,
    pub title: String,
    pub is_hidden: bool,
    stage: String,
}

/// The tabs of one browser, in the order of their numbers.
#[derive(Debug)]
pub struct Tabs {
    list: watch::Sender<Vec<Arc<Tab>>>,
    /// The browser is gone. Changes together with the list.
    is_over: AtomicBool,
    count: AtomicU32,
    /// A person has only one.
    hand: Arc<AsyncMutex<Hand>>,
}

impl Tabs {
    pub fn new(hand: Hand) -> Self {
        Self {
            list: watch::Sender::default(),
            is_over: AtomicBool::new(false),
            count: AtomicU32::new(0),
            hand: Arc::new(AsyncMutex::new(hand)),
        }
    }

    pub fn make(self: &Arc<Self>, target: String, link: Arc<Link>) -> Arc<Tab> {
        let id = TabId(self.count.fetch_add(1, Ordering::Relaxed) + 1);
        Arc::new(Tab {
            id,
            target,
            link,
            state: watch::Sender::default(),
            numbers: AsyncMutex::new(Numbers {
                next: 1,
                frames: BTreeMap::new(),
            }),
            mouse: Mutex::default(),
            hand: Arc::clone(&self.hand),
            others: self.list.subscribe(),
        })
    }

    pub fn show(&self, tab: Arc<Tab>) {
        self.list.send_modify(|list| {
            // Nobody would take it out any more, and a tab in the list keeps the channel open.
            if self.is_over.load(Ordering::Relaxed) {
                tab.note(|state| state.is_closed = true);
                return;
            }
            // Firefox tells of a tab again when a page gets another process.
            list.retain(|other| other.id != tab.id);
            list.push(tab);
            list.sort_by_key(|tab| tab.id);
            list.retain(|tab| !tab.state.borrow().is_closed);
        });
    }

    pub fn remove(&self, tab: &Tab) {
        // Both at once: whoever has waited for its end does not find it in the list any more.
        self.list.send_modify(|list| {
            list.retain(|other| other.id != tab.id);
            tab.note(|state| state.is_closed = true);
        });
    }

    /// The browser is gone, and all of its tabs with it.
    pub fn close(&self) {
        self.list.send_modify(|list| {
            self.is_over.store(true, Ordering::Relaxed);
            for tab in list.drain(..) {
                tab.note(|state| state.is_closed = true);
            }
        });
    }

    pub fn list(&self) -> Vec<Arc<Tab>> {
        self.list.borrow().clone()
    }

    /// The first tab, which comes a little later than its window. `None`: there is none.
    pub async fn first(&self, patience: Duration) -> Option<Arc<Tab>> {
        let mut list = self.list.subscribe();
        let there_is = list.wait_for(|list| !list.is_empty());
        let list = timeout(patience, there_is).await.ok()?.ok()?;
        list.first().cloned()
    }

    /// Waits until the tab of a target can be worked with.
    pub async fn with_target(&self, target: &str) -> Option<Arc<Tab>> {
        let mut list = self.list.subscribe();
        let find = |list: &Vec<Arc<Tab>>| list.iter().find(|tab| tab.target == target).cloned();
        let there_is = list.wait_for(|list| find(list).is_some());
        let list = timeout(ANSWERS_IN, there_is).await.ok()?.ok()?;
        find(&list)
    }
}

/// Which frame gave which numbers to its elements.
#[derive(Debug)]
struct Numbers {
    next: u32,
    /// The first number of every frame that has got some.
    frames: BTreeMap<u32, String>,
}

/// A page and everything a person can do with it. The mouse and the keys are in `act.rs`.
#[derive(Debug)]
pub struct Tab {
    id: TabId,
    target: String,
    pub(crate) link: Arc<Link>,
    pub(crate) state: watch::Sender<State>,
    numbers: AsyncMutex<Numbers>,
    pub(crate) mouse: Mutex<Option<Point>>,
    pub(crate) hand: Arc<AsyncMutex<Hand>>,
    pub(crate) others: watch::Receiver<Vec<Arc<Tab>>>,
}

#[derive(Deserialize)]
struct Told {
    lines: Vec<String>,
    next: u32,
    is_cut: bool,
    title: String,
}

#[derive(Debug, Deserialize)]
struct Owner {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    name: String,
}

impl Tab {
    #[must_use]
    pub fn id(&self) -> TabId {
        self.id
    }

    pub(crate) fn target(&self) -> &str {
        &self.target
    }

    #[must_use]
    pub fn address(&self) -> String {
        self.state.borrow().address.clone()
    }

    /// Waits until the page is at an address like that.
    pub async fn until_at(&self, is_wanted: impl Fn(&str) -> bool) {
        let mut state = self.state.subscribe();
        // The other end lives as long as this tab.
        let _ = state.wait_for(|state| is_wanted(&state.address)).await;
    }

    pub(crate) fn note(&self, change: impl FnOnce(&mut State)) {
        self.state.send_modify(change);
    }

    /// For a tab that was there before it was looked at.
    pub(crate) async fn look_at_stage(&self) {
        let before = self.state.borrow().documents;
        let Ok(view) = self.glance().await else {
            return;
        };
        self.note(|state| {
            if state.documents == before {
                state.stage = match view.stage.as_str() {
                    "loading" => Stage::Begun,
                    "interactive" => Stage::Ready,
                    _ => Stage::Loaded,
                };
            }
        });
    }

    async fn glance(&self) -> Result<View, DriveError> {
        let view = timeout(GLANCES_IN, self.view()).await;
        view.unwrap_or_else(|_| Err(DriveError::Silent("its title".to_owned())))
    }

    /// Does the work unless the page asks something, which stops everything in it.
    pub(crate) async fn unless_asked<T>(
        &self,
        work: impl Future<Output = Result<T, DriveError>>,
    ) -> Result<T, DriveError> {
        let mut state = self.state.subscribe();
        tokio::select! {
            biased;
            stopped = state.wait_for(|state| state.is_closed || state.dialog.is_some()) => {
                Err(match stopped {
                    Ok(state) if !state.is_closed => match &state.dialog {
                        Some(dialog) => DriveError::Asks(dialog.clone()),
                        None => DriveError::Closed,
                    },
                    _ => DriveError::Closed,
                })
            }
            done = work => done,
        }
    }

    /// Asks the script beside the page.
    pub(crate) async fn look<T: DeserializeOwned>(
        &self,
        frame: &Frame,
        what: &str,
        about: &[Value],
    ) -> Result<T, DriveError> {
        let about: Vec<String> = about.iter().map(Value::to_string).collect();
        let script = format!("{}.{what}({})", PAGE.trim_end(), about.join(","));
        let told = self.unless_asked(self.link.evaluate(frame, &script, ANSWERS_IN));
        serde_json::from_value(told.await?).map_err(|error| {
            tracing::warn!(what, %error, "a page tells something else than asked");
            DriveError::Nonsense("not what was asked for")
        })
    }

    /// The page itself comes first.
    pub(crate) async fn frames(&self) -> Result<Vec<Frame>, DriveError> {
        let frames = self.unless_asked(self.link.frames()).await?;
        if frames.is_empty() {
            return Err(DriveError::Nonsense("a page without frames"));
        }
        Ok(frames)
    }

    pub(crate) async fn main_frame(&self) -> Result<Frame, DriveError> {
        Ok(self.frames().await?.swap_remove(0))
    }

    pub async fn view(&self) -> Result<View, DriveError> {
        self.look(&self.main_frame().await?, "view", &[]).await
    }

    /// `None` when nobody can see the frame.
    async fn owner(
        &self,
        frames: &[Frame],
        place: usize,
        is_wanted: bool,
    ) -> Result<Option<Owner>, DriveError> {
        let Some(around) = frames[place].around else {
            return Ok(None);
        };
        let function = format!("(e) => {}.frame(e, {is_wanted})", PAGE.trim_end());
        let owner = self.link.owner(&frames[place], &frames[around], &function);
        let owner = self.unless_asked(owner).await?;
        let owner: Option<Owner> =
            serde_json::from_value(owner).map_err(|_| DriveError::Nonsense("a frame"))?;
        Ok(owner.filter(|owner| owner.width >= SMALLEST_FRAME && owner.height >= SMALLEST_FRAME))
    }

    /// Where the window of a frame begins in the window of the page.
    pub(crate) async fn shift(
        &self,
        frames: &[Frame],
        mut place: usize,
    ) -> Result<Point, DriveError> {
        let mut shift = Point { x: 0., y: 0. };
        while let Some(around) = frames[place].around {
            let owner = self.owner(frames, place, true).await?;
            let owner = owner.ok_or(DriveError::Hidden("its frame".to_owned()))?;
            shift.x += owner.x;
            shift.y += owner.y;
            place = around;
        }
        Ok(shift)
    }

    /// The frame that has given a number to an element.
    pub(crate) async fn frame_of(&self, element: ElementId) -> Option<String> {
        let numbers = self.numbers.lock().await;
        if element.0 >= numbers.next {
            return None;
        }
        let first = numbers.frames.range(..=element.0).next_back();
        first.map(|(_, frame)| frame.clone())
    }

    /// Everything a person could use on the page. `is_full`: and everything they could read.
    pub async fn snapshot(&self, is_full: bool, limit: usize) -> Result<Snapshot, DriveError> {
        let frames = self.frames().await?;
        let mut lines: Vec<String> = Vec::new();
        let mut depths: Vec<Option<usize>> = Vec::new();
        let (mut title, mut is_cut) = (String::new(), frames.len() > MOST_FRAMES);
        for (place, frame) in frames.iter().enumerate().take(MOST_FRAMES) {
            let mut depth = 0;
            let mut heading = None;
            if let Some(around) = frame.around {
                let owner = match depths[around] {
                    Some(above) => {
                        depth = above + 1;
                        // A frame may leave while others are looked at.
                        self.owner(&frames, place, false).await.ok().flatten()
                    }
                    None => None,
                };
                let Some(owner) = owner else {
                    depths.push(None);
                    continue;
                };
                let pad = "  ".repeat(depth - 1);
                let from = site(&frame.address);
                heading = Some(format!("{pad}- frame {:?} origin={from}", owner.name));
            }
            depths.push(Some(depth));
            // Until the frame has said how many numbers it has taken, nobody else gets any.
            let mut numbers = self.numbers.lock().await;
            let next = numbers.next;
            let left = limit.saturating_sub(lines.len());
            let ask = json!({ "full": is_full, "limit": left, "next": next });
            let told: Told = match self.look(frame, "snapshot", &[ask]).await {
                Ok(told) => told,
                Err(_) if place > 0 => continue,
                Err(error) => return Err(error),
            };
            if told.next > next {
                numbers.frames.insert(next, frame.id.clone());
                numbers.next = told.next;
            }
            drop(numbers);
            if place == 0 {
                title = told.title;
            }
            is_cut |= told.is_cut;
            if !told.lines.is_empty() {
                lines.extend(heading);
            }
            let pad = "  ".repeat(depth);
            lines.extend(told.lines.iter().map(|line| format!("{pad}{line}")));
        }
        Ok(Snapshot {
            tab_id: self.id,
            url: self.address(),
            title,
            elements: lines.join("\n"),
            is_cut,
        })
    }

    /// What a person reads there, as Markdown.
    pub async fn text(&self) -> Result<String, DriveError> {
        self.look(&self.main_frame().await?, "text", &[]).await
    }

    /// Opens `address` and waits until as much of it is there.
    pub async fn go(
        &self,
        address: &str,
        stage: Stage,
        patience: Duration,
    ) -> Result<(), DriveError> {
        let before = self.state.borrow().documents;
        self.note(|state| state.failure = None);
        let go = async {
            if self.link.go(address).await? {
                self.arrive(before, stage).await?;
            }
            Ok(())
        };
        let went = timeout(patience, self.unless_asked(go)).await;
        went.unwrap_or_else(|_| Err(DriveError::Silent(address.to_owned())))
    }

    /// Sends the tab to a page and does not look at what comes of it.
    pub async fn set_out(&self, address: &str) -> Result<(), DriveError> {
        self.link.go(address).await.map(|_| ())
    }

    /// `false`: there is nothing in that direction.
    pub async fn travel(
        &self,
        travel: Travel,
        stage: Stage,
        patience: Duration,
    ) -> Result<bool, DriveError> {
        let before = self.state.borrow().documents;
        self.note(|state| state.failure = None);
        let go = async {
            let goes = self.link.travel(travel).await?;
            if goes {
                // A step inside of the same document brings no other one.
                let arrives = timeout(Duration::from_secs(1), self.begins(before));
                if arrives.await.is_ok() {
                    self.arrive(before, stage).await?;
                }
            }
            Ok(goes)
        };
        let went = timeout(patience, self.unless_asked(go)).await;
        went.unwrap_or_else(|_| Err(DriveError::Silent("the page".to_owned())))
    }

    async fn begins(&self, before: u64) {
        let mut state = self.state.subscribe();
        let begun = state.wait_for(|state| state.is_moving || state.documents > before);
        // Whether the tab is still there is asked elsewhere.
        let _ = begun.await;
    }

    async fn arrive(&self, before: u64, stage: Stage) -> Result<(), DriveError> {
        let mut state = self.state.subscribe();
        let there = |state: &State| state.documents > before && state.stage >= stage;
        let arrived = state.wait_for(|state| state.failure.is_some() || there(state));
        match arrived
            .await
            .map_err(|_| DriveError::Closed)?
            .failure
            .clone()
        {
            Some(problem) => Err(DriveError::NotThere(problem)),
            None => Ok(()),
        }
    }

    /// Opens an empty page with the address of a real site. The site does not exist: the
    /// browser is answered from here, and nothing goes to the network. Tells the headers it has asked
    /// with. The second time it tells there what the page wanted to know the first time.
    pub async fn go_nowhere(&self) -> Result<Value, DriveError> {
        self.link.intercept().await?;
        for _ in 0..2 {
            self.go(EMPTY, Stage::Loaded, ANSWERS_IN).await?;
        }
        Ok(self.link.asked())
    }

    /// The script is an expression; a promise is waited for.
    pub async fn evaluate(&self, script: &str, patience: Duration) -> Result<Value, DriveError> {
        let frame = self.main_frame().await?;
        self.unless_asked(self.link.evaluate(&frame, script, patience))
            .await
    }

    /// What can be seen of the page now, not wider than `widest`.
    pub async fn picture(&self, widest: u32) -> Result<Picture, DriveError> {
        let view = self.view().await?;
        let taken = self.unless_asked(self.link.picture(&view)).await?;
        let made = tokio::task::spawn_blocking(move || picture::fit(&taken, view.width, widest));
        made.await.map_err(|_| DriveError::Nonsense("a picture"))?
    }

    /// Looks again and again until the page is as wanted.
    pub async fn wait(&self, condition: &Condition, patience: Duration) -> Result<(), DriveError> {
        let wait = async {
            loop {
                match self.is_so(condition).await {
                    Ok(true) => return Ok(()),
                    // The page may be changing right now.
                    Ok(false) | Err(DriveError::Refused { .. } | DriveError::Silent(_)) => {}
                    Err(error) => return Err(error),
                }
                sleep(LOOK_EVERY).await;
            }
        };
        let waited = timeout(patience, wait).await;
        waited.unwrap_or_else(|_| Err(DriveError::Silent(format!("{condition:?}"))))
    }

    async fn is_so(&self, condition: &Condition) -> Result<bool, DriveError> {
        let (what, about, wanted) = match condition {
            Condition::Address(part) => return Ok(self.address().contains(part)),
            Condition::Text(text) => ("has_text", text, true),
            Condition::NoText(text) => ("has_text", text, false),
            Condition::Seen(selector) => ("is_seen", selector, true),
            Condition::NotSeen(selector) => ("is_seen", selector, false),
        };
        let frame = self.main_frame().await?;
        let told: bool = self.look(&frame, what, &[json!(about)]).await?;
        Ok(told == wanted)
    }

    /// Answers the question of the page.
    pub async fn answer(&self, accept: bool, words: Option<&str>) -> Result<Dialog, DriveError> {
        let dialog = self.state.borrow().dialog.clone();
        let dialog = dialog.ok_or(DriveError::NoQuestion)?;
        self.link.answer(accept, words).await?;
        let mut state = self.state.subscribe();
        let over = state.wait_for(|state| state.dialog.is_none() || state.is_closed);
        let _ = timeout(ANSWERS_IN, over).await;
        Ok(dialog)
    }

    /// In front of the other tabs of its window.
    pub async fn come_forward(&self) -> Result<(), DriveError> {
        self.link.come_forward().await
    }

    pub async fn close(&self) -> Result<(), DriveError> {
        self.link.close().await?;
        let mut state = self.state.subscribe();
        let _ = timeout(ANSWERS_IN, state.wait_for(|state| state.is_closed)).await;
        Ok(())
    }

    /// What a person sees on the tab itself.
    pub async fn about(&self) -> hp_domain::page::Tab {
        let view = self.glance().await.ok();
        let state = self.state.borrow().clone();
        hp_domain::page::Tab {
            tab_id: self.id,
            title: view
                .as_ref()
                .map_or_else(String::new, |view| view.title.clone()),
            url: state.address,
            is_active: view.is_some_and(|view| !view.is_hidden) || state.dialog.is_some(),
            dialog: state.dialog,
        }
    }
}

pub(crate) fn named(role: &str, name: &str) -> Named {
    Named {
        role: role.to_owned(),
        name: name.to_owned(),
    }
}
