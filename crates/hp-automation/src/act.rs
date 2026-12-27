//! The mouse and the keys: everything a person does to a page. A page gets the same events as
//! from a person; nothing is done to it from a script.

use std::sync::{Arc, PoisonError};
use std::time::Duration;

use hp_domain::page::{Modifier, MouseButton, Named, Outcome, Point, Scroll, Stage, Target};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep, sleep_until, timeout};

use crate::DriveError;
use crate::hand::{Area, Hand};
use crate::keys::Key;
use crate::link::{Frame, Link, Modifiers, Mouse, Move};
use crate::tab::{Tab, View, named};

/// What a person holds for "select all".
const SHORTCUT: Modifier = if cfg!(target_os = "macos") {
    Modifier::Meta
} else {
    Modifier::Control
};
/// One notch of a wheel.
const NOTCH: f64 = 100.;
/// Further than this nobody turns a wheel.
const FAR: f64 = 4000.;
/// At one go, however far it is. Where the page is then is told anyway.
const MOST_NOTCHES: u32 = 200;
/// Longer texts are pasted, as a person does.
const LONGEST_TYPED: usize = 300;
/// A page answers a click in this time or not at all.
const REACTS_IN: Duration = Duration::from_millis(500);
const OPENS_IN: Duration = Duration::from_secs(10);
/// Pages scroll softly.
const SCROLLS_IN: Duration = Duration::from_millis(200);
const ATTEMPTS: usize = 5;

/// How a click is done.
#[derive(Debug, Clone, Default)]
pub struct Click {
    pub button: MouseButton,
    /// Two for a double click.
    pub count: u8,
    pub held: Vec<Modifier>,
}

/// An element and the page it is on.
struct Found {
    frame: Frame,
    /// Where the window of that page begins.
    shift: Point,
    /// How the script beside the page is asked for it.
    query: Value,
    missing: DriveError,
}

#[derive(Debug, Deserialize)]
struct Spot {
    role: String,
    name: String,
    is_disabled: bool,
    is_editable: bool,
    /// `None`: it takes no place on the page.
    #[serde(rename = "box")]
    area: Option<Area>,
    /// How far it is from the middle of the window; `None` if it can be seen.
    away: Option<f64>,
    /// Where to turn the wheel for it.
    wheel: Option<Point>,
}

impl Spot {
    fn named(&self) -> Named {
        named(&self.role, &self.name)
    }
}

/// How things stood before something was done.
struct Before {
    documents: u64,
    newest: u32,
}

/// Everything that is held down. It is let go even when the work is broken off.
struct Grip<'a> {
    tab: &'a Tab,
    link: Arc<Link>,
    keys: Vec<Key>,
    button: Option<MouseButton>,
    modifiers: Modifiers,
}

impl Drop for Grip<'_> {
    fn drop(&mut self) {
        let (button, keys) = (self.button.take(), std::mem::take(&mut self.keys));
        if button.is_none() && keys.is_empty() {
            return;
        }
        let (link, at) = (Arc::clone(&self.link), self.tab.mouse_at());
        tokio::spawn(async move {
            // The browser may be gone, and then nothing is held any more.
            if button.is_some() {
                let up = mouse(Move::Up, button, at, 1, Modifiers::default());
                let _ = link.mouse(up).await;
            }
            for key in keys.iter().rev() {
                let _ = link.key(key, false, Modifiers::default()).await;
            }
        });
    }
}

/// `button`: the one it is about, or that is held along the way.
fn mouse(
    what: Move,
    button: Option<MouseButton>,
    at: Point,
    clicks: u8,
    modifiers: Modifiers,
) -> Mouse {
    Mouse {
        what,
        at,
        button,
        held: match button.filter(|_| what != Move::Up) {
            None => 0,
            Some(MouseButton::Left) => 1,
            Some(MouseButton::Right) => 2,
            Some(MouseButton::Middle) => 4,
        },
        clicks,
        modifiers,
    }
}

impl<'a> Grip<'a> {
    fn new(tab: &'a Tab) -> Self {
        Self {
            tab,
            link: Arc::clone(&tab.link),
            keys: Vec::new(),
            button: None,
            modifiers: Modifiers::default(),
        }
    }

    async fn key(&mut self, key: &Key, is_down: bool) -> Result<(), DriveError> {
        let sends = async {
            // Not before: a question of the page may be in the way of the browser hearing of it.
            if is_down {
                self.keys.push(key.clone());
            } else {
                self.keys.retain(|held| held != key);
            }
            self.link.key(key, is_down, self.modifiers).await
        };
        self.tab.unless_asked(sends).await
    }

    async fn hold(&mut self, modifier: Modifier, is_down: bool) -> Result<(), DriveError> {
        self.modifiers.set(modifier, is_down);
        self.key(&Key::modifier(modifier), is_down).await
    }

    /// Down and up again.
    async fn tap(&mut self, key: &Key, hand: &mut Hand) -> Result<(), DriveError> {
        self.key(key, true).await?;
        sleep(hand.pause(30., 90.)).await;
        self.key(key, false).await
    }

    async fn mouse(
        &mut self,
        what: Move,
        button: Option<MouseButton>,
        at: Point,
        clicks: u8,
    ) -> Result<(), DriveError> {
        let sends = async {
            // As with the keys.
            self.button = button.filter(|_| what != Move::Up);
            let mouse = mouse(what, button, at, clicks, self.modifiers);
            self.link.mouse(mouse).await
        };
        self.tab.unless_asked(sends).await
    }

    /// Where the mouse is, `count` times.
    async fn click(
        &mut self,
        button: MouseButton,
        count: u8,
        hand: &mut Hand,
    ) -> Result<(), DriveError> {
        let at = self.tab.mouse_at();
        for click in 1..=count.max(1) {
            if click > 1 {
                sleep(hand.pause(80., 150.)).await;
            }
            self.mouse(Move::Down, Some(button), at, click).await?;
            sleep(hand.pause(40., 120.)).await;
            self.mouse(Move::Up, Some(button), at, click).await?;
        }
        Ok(())
    }

    async fn go_to(&mut self, to: Point, width: f64, hand: &mut Hand) -> Result<(), DriveError> {
        let begins = Instant::now();
        for (when, at) in hand.way(self.tab.mouse_at(), to, width) {
            sleep_until(begins + when).await;
            self.mouse(Move::Along, self.button, at, 0).await?;
            *self
                .tab
                .mouse
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(at);
        }
        Ok(())
    }
}

impl Tab {
    /// The mouse of a person who has just come from the tabs is somewhere near them.
    fn mouse_at(&self) -> Point {
        let mouse = self.mouse.lock().unwrap_or_else(PoisonError::into_inner);
        mouse.unwrap_or(Point { x: 320., y: 8. })
    }

    /// Refuses when the page would not hear anything.
    async fn before(&self) -> Result<Before, DriveError> {
        self.unless_asked(async { Ok(()) }).await?;
        if self.view().await?.is_hidden {
            self.come_forward().await?;
        }
        let newest = self.others.borrow().last().map_or(0, |tab| tab.id().0);
        let documents = self.state.borrow().documents;
        Ok(Before { documents, newest })
    }

    /// Gives the page time to answer and tells what has come of it.
    async fn outcome(
        &self,
        before: Before,
        target: Option<Named>,
        done: Result<(), DriveError>,
    ) -> Result<Outcome, DriveError> {
        match done {
            // A question of the page or its end is an answer too.
            Ok(()) | Err(DriveError::Asks(_) | DriveError::Closed) => {}
            Err(error) => return Err(error),
        }
        let mut state = self.state.subscribe();
        let mut others = self.others.clone();
        let newest = |tabs: &Vec<Arc<Self>>| tabs.last().map_or(0, |tab| tab.id().0);
        let something = async {
            tokio::select! {
                _ = state.wait_for(|state| {
                    state.documents > before.documents || state.is_moving
                        || state.dialog.is_some() || state.is_closed
                }) => {}
                _ = others.wait_for(|tabs| newest(tabs) > before.newest) => {}
            }
        };
        let _ = timeout(REACTS_IN, something).await;
        let opened = |state: &crate::tab::State| {
            (!state.is_moving && state.stage >= Stage::Ready)
                || state.dialog.is_some()
                || state.is_closed
        };
        // A page that loads for ever is there all the same.
        let _ = timeout(OPENS_IN, state.wait_for(opened)).await;
        let newest = newest(&self.others.borrow());
        let state = self.state.borrow().clone();
        Ok(Outcome {
            target,
            url: state.address,
            has_navigated: state.documents > before.documents,
            opened_tab: (newest > before.newest).then_some(hp_domain::page::TabId(newest)),
            dialog: state.dialog,
        })
    }

    async fn find(&self, target: &Target) -> Result<Found, DriveError> {
        let frames = self.frames().await?;
        let (place, query, missing) = match target {
            Target::Element(element) => {
                let stale = DriveError::Stale(*element);
                let frame = self.frame_of(*element).await.ok_or_else(|| stale.clone())?;
                let place = frames.iter().position(|known| known.id == frame);
                (
                    place.ok_or_else(|| stale.clone())?,
                    json!({ "number": element.0 }),
                    stale,
                )
            }
            Target::Selector(selector) => (
                0,
                json!({ "selector": selector }),
                DriveError::NoMatch(selector.clone()),
            ),
            Target::Point(_) => return Err(DriveError::Nonsense("a point is not an element")),
        };
        Ok(Found {
            shift: self.shift(&frames, place).await?,
            frame: frames[place].clone(),
            query,
            missing,
        })
    }

    async fn spot(&self, found: &Found) -> Result<Spot, DriveError> {
        let query = std::slice::from_ref(&found.query);
        let spot: Option<Spot> = self.look(&found.frame, "spot", query).await?;
        spot.ok_or_else(|| found.missing.clone())
    }

    /// Scrolls until the element can be seen.
    async fn bring(&self, found: &Found, hand: &mut Hand) -> Result<(Spot, Area), DriveError> {
        for attempt in 0..ATTEMPTS {
            let spot = self.spot(found).await?;
            let Some(area) = spot.area else {
                return Err(DriveError::Hidden(spot.named().to_string()));
            };
            let Some(away) = spot.away else {
                return Ok((spot, area));
            };
            match spot.wheel {
                Some(at) if attempt < 2 && away.abs() < FAR => {
                    let at = Point {
                        x: at.x + found.shift.x,
                        y: at.y + found.shift.y,
                    };
                    self.turn(at, 0., away, hand).await?;
                }
                _ => {
                    let query = std::slice::from_ref(&found.query);
                    self.look::<Value>(&found.frame, "show", query).await?;
                }
            }
            sleep(SCROLLS_IN).await;
        }
        let spot = self.spot(found).await?;
        match (spot.area, spot.away) {
            (Some(area), None) => Ok((spot, area)),
            _ => Err(DriveError::Hidden(spot.named().to_string())),
        }
    }

    /// Turns the wheel notch by notch.
    async fn turn(
        &self,
        at: Point,
        right: f64,
        down: f64,
        hand: &mut Hand,
    ) -> Result<(), DriveError> {
        for (way, is_down) in [(right, false), (down, true)] {
            let mut left = way.abs().min(f64::from(MOST_NOTCHES) * NOTCH);
            while left >= NOTCH / 2. {
                let notch = NOTCH.copysign(way);
                let (right, down) = if is_down { (0., notch) } else { (notch, 0.) };
                self.unless_asked(self.link.wheel(at, right, down)).await?;
                sleep(hand.pause(30., 90.)).await;
                left -= NOTCH;
            }
        }
        Ok(())
    }

    /// Brings the mouse over the target and makes sure that nothing else is there.
    async fn aim(
        &self,
        target: &Target,
        grip: &mut Grip<'_>,
        hand: &mut Hand,
    ) -> Result<Option<Spot>, DriveError> {
        if let Target::Point(at) = target {
            grip.go_to(*at, 40., hand).await?;
            return Ok(None);
        }
        let mut found = self.find(target).await?;
        let mut covered = None;
        for attempt in 0..ATTEMPTS {
            let (spot, area) = self.bring(&found, hand).await?;
            let inside = hand.inside(area);
            let to = Point {
                x: inside.x + found.shift.x,
                y: inside.y + found.shift.y,
            };
            if found.frame.around.is_some() && !self.is_in_window(to).await? && attempt == 0 {
                // The frame is out of sight itself.
                let query = std::slice::from_ref(&found.query);
                self.look::<Value>(&found.frame, "show", query).await?;
                sleep(SCROLLS_IN).await;
                found = self.find(target).await?;
                continue;
            }
            grip.go_to(to, area.width.min(area.height), hand).await?;
            // The page may have moved under the hand meanwhile.
            let about = [found.query.clone(), json!(inside.x), json!(inside.y)];
            let cover: Option<Named> = self.look(&found.frame, "cover", &about).await?;
            match cover {
                None => return Ok(Some(spot)),
                Some(cover) => covered = Some(cover),
            }
        }
        Err(covered.map_or(
            DriveError::Silent("the mouse".to_owned()),
            DriveError::Covered,
        ))
    }

    async fn is_in_window(&self, at: Point) -> Result<bool, DriveError> {
        let view = self.view().await?;
        Ok((0. ..view.width).contains(&at.x) && (0. ..view.height).contains(&at.y))
    }

    pub async fn click(&self, target: &Target, click: &Click) -> Result<Outcome, DriveError> {
        let mut hand = self.hand.lock().await;
        let before = self.before().await?;
        let mut grip = Grip::new(self);
        let spot = self.aim(target, &mut grip, &mut hand).await?;
        if let Some(spot) = spot.as_ref().filter(|spot| spot.is_disabled) {
            return Err(DriveError::Disabled(spot.named()));
        }
        let clicks = async {
            for modifier in &click.held {
                grip.hold(*modifier, true).await?;
                sleep(hand.pause(40., 90.)).await;
            }
            grip.click(click.button, click.count, &mut hand).await?;
            for modifier in click.held.iter().rev() {
                sleep(hand.pause(30., 70.)).await;
                grip.hold(*modifier, false).await?;
            }
            Ok(())
        };
        let done = clicks.await;
        self.outcome(before, spot.map(|spot| spot.named()), done)
            .await
    }

    pub async fn hover(&self, target: &Target) -> Result<Outcome, DriveError> {
        let mut hand = self.hand.lock().await;
        let before = self.before().await?;
        let mut grip = Grip::new(self);
        let spot = self.aim(target, &mut grip, &mut hand).await?;
        self.outcome(before, spot.map(|spot| spot.named()), Ok(()))
            .await
    }

    /// Types into the target, or wherever the cursor stands.
    pub async fn write(
        &self,
        target: Option<&Target>,
        text: &str,
        is_cleared: bool,
        is_submitted: bool,
    ) -> Result<Outcome, DriveError> {
        let mut hand = self.hand.lock().await;
        let hand = &mut *hand;
        let before = self.before().await?;
        let mut grip = Grip::new(self);
        let mut name = None;
        if let Some(target) = target {
            let spot = self.put_cursor(target, &mut grip, hand).await?;
            name = spot.map(|spot| spot.named());
        }
        let writes = async {
            if is_cleared {
                grip.hold(SHORTCUT, true).await?;
                sleep(hand.pause(40., 90.)).await;
                let mut all = Key::of('a');
                all.text = None;
                grip.tap(&all, hand).await?;
                grip.hold(SHORTCUT, false).await?;
                sleep(hand.pause(60., 150.)).await;
                grip.tap(&Key::of('\u{8}'), hand).await?;
                sleep(hand.pause(60., 150.)).await;
            }
            if text.chars().count() > LONGEST_TYPED {
                self.unless_asked(self.link.paste(text)).await?;
            } else {
                type_out(text, &mut grip, hand).await?;
            }
            if is_submitted {
                sleep(hand.pause(100., 300.)).await;
                grip.tap(&Key::of('\n'), hand).await?;
            }
            Ok(())
        };
        let done = writes.await;
        self.outcome(before, name, done).await
    }

    /// Into a field, unless it is there already.
    async fn put_cursor(
        &self,
        target: &Target,
        grip: &mut Grip<'_>,
        hand: &mut Hand,
    ) -> Result<Option<Spot>, DriveError> {
        if let Target::Point(_) = target {
            self.aim(target, grip, hand).await?;
            grip.click(MouseButton::Left, 1, hand).await?;
            return Ok(None);
        }
        let found = self.find(target).await?;
        let spot = self.spot(&found).await?;
        if !spot.is_editable {
            return Err(DriveError::NotEditable(spot.named()));
        }
        if spot.is_disabled {
            return Err(DriveError::Disabled(spot.named()));
        }
        let query = std::slice::from_ref(&found.query);
        if !self.look::<bool>(&found.frame, "has_focus", query).await? {
            self.aim(target, grip, hand).await?;
            grip.click(MouseButton::Left, 1, hand).await?;
            sleep(hand.pause(80., 200.)).await;
        }
        Ok(Some(spot))
    }

    /// `Control+a`, `Enter`: as it is written, `count` times.
    pub async fn press(&self, chord: &str, count: u8) -> Result<Outcome, DriveError> {
        let (held, key) = Key::chord(chord).ok_or_else(|| DriveError::NoKey(chord.to_owned()))?;
        if key.is_paste(&held) {
            return Err(DriveError::Clipboard);
        }
        let mut hand = self.hand.lock().await;
        let before = self.before().await?;
        let mut grip = Grip::new(self);
        let presses = async {
            for modifier in &held {
                grip.hold(*modifier, true).await?;
                sleep(hand.pause(40., 90.)).await;
            }
            for _ in 0..count.max(1) {
                grip.tap(&key, &mut hand).await?;
                sleep(hand.pause(40., 110.)).await;
            }
            for modifier in held.iter().rev() {
                grip.hold(*modifier, false).await?;
            }
            Ok(())
        };
        let done = presses.await;
        self.outcome(before, None, done).await
    }

    /// Chooses options of a list by what is written on them and tells what is chosen now.
    pub async fn choose(
        &self,
        target: &Target,
        wanted: &[String],
    ) -> Result<(Outcome, Vec<String>), DriveError> {
        #[derive(Deserialize)]
        struct Options {
            is_multiple: bool,
            steps: Vec<i64>,
        }
        let mut hand = self.hand.lock().await;
        let hand = &mut *hand;
        let before = self.before().await?;
        let mut grip = Grip::new(self);
        let found = self.find(target).await?;
        let (spot, _) = self.bring(&found, hand).await?;
        if spot.is_disabled {
            return Err(DriveError::Disabled(spot.named()));
        }
        let about = [found.query.clone(), json!(wanted)];
        let options: Option<Options> = self.look(&found.frame, "options", &about).await?;
        let options = options.ok_or_else(|| DriveError::NotAList(spot.named()))?;
        let mut steps = Vec::new();
        for (step, option) in options.steps.iter().zip(wanted) {
            let step = u32::try_from(*step);
            steps.push(step.map_err(|_| DriveError::NoOption(option.clone()))?);
        }
        let query = std::slice::from_ref(&found.query);
        if options.is_multiple {
            for (place, step) in steps.iter().enumerate() {
                let about = [found.query.clone(), json!(step)];
                let area: Area = self.look(&found.frame, "option_box", &about).await?;
                let inside = hand.inside(area);
                let to = Point {
                    x: inside.x + found.shift.x,
                    y: inside.y + found.shift.y,
                };
                grip.go_to(to, area.height, hand).await?;
                if place == 1 {
                    grip.hold(SHORTCUT, true).await?;
                }
                grip.click(MouseButton::Left, 1, hand).await?;
            }
            if steps.len() > 1 {
                grip.hold(SHORTCUT, false).await?;
            }
        } else if let Some(step) = steps.first() {
            // A click would open a menu that is no part of the page.
            self.look::<Value>(&found.frame, "focus", query).await?;
            if cfg!(target_os = "macos") {
                self.choose_by_letter(&found, *step, &mut grip, hand)
                    .await?;
            } else {
                for name in std::iter::once("Home").chain((0..*step).map(|_| "ArrowDown")) {
                    if let Some((_, key)) = Key::chord(name) {
                        grip.tap(&key, hand).await?;
                    }
                }
            }
        }
        let outcome = self.outcome(before, Some(spot.named()), Ok(())).await?;
        // Another page has nothing to tell about the list.
        let chosen = self.look(&found.frame, "chosen", query).await;
        Ok((outcome, chosen.unwrap_or_default()))
    }

    /// On a Mac an arrow opens the menu of a list. A letter goes round the options that begin
    /// with it.
    async fn choose_by_letter(
        &self,
        list: &Found,
        step: u32,
        grip: &mut Grip<'_>,
        hand: &mut Hand,
    ) -> Result<(), DriveError> {
        #[derive(Deserialize)]
        struct First {
            letter: String,
            times: u32,
        }
        let about = [list.query.clone(), json!(step)];
        let first: First = self.look(&list.frame, "first_letter", &about).await?;
        for _ in 0..first.times {
            if self.look(&list.frame, "is_chosen", &about).await? {
                break;
            }
            type_out(&first.letter, grip, hand).await?;
        }
        Ok(())
    }

    /// Tells where the page is afterwards.
    pub async fn scroll(&self, scroll: &Scroll) -> Result<View, DriveError> {
        let mut hand = self.hand.lock().await;
        let hand = &mut *hand;
        self.before().await?;
        let view = self.view().await?;
        let middle = Point {
            x: view.width / 2.,
            y: view.height / 2.,
        };
        match scroll {
            Scroll::To(target) => {
                let found = self.find(target).await?;
                self.bring(&found, hand).await?;
            }
            Scroll::By { down, right } => self.turn(middle, *right, *down, hand).await?,
            Scroll::Top | Scroll::Bottom => {
                let way = if *scroll == Scroll::Top { -1. } else { 1. };
                let mut top = view.top;
                for _ in 0..MOST_NOTCHES / 5 {
                    self.turn(middle, 0., way * 5. * NOTCH, hand).await?;
                    sleep(SCROLLS_IN).await;
                    let now = self.view().await?.top;
                    if (now - top).abs() < 1. {
                        break;
                    }
                    top = now;
                }
            }
        }
        sleep(SCROLLS_IN).await;
        self.view().await
    }

    /// Takes one thing with the mouse and lets it go over another.
    pub async fn drag(&self, from: &Target, to: &Target) -> Result<Outcome, DriveError> {
        let mut hand = self.hand.lock().await;
        let before = self.before().await?;
        let mut grip = Grip::new(self);
        let spot = self.aim(from, &mut grip, &mut hand).await?;
        let to = match to {
            Target::Point(to) => *to,
            to => {
                let found = self.find(to).await?;
                let area = self.spot(&found).await?.area;
                let inside = hand.inside(area.ok_or(found.missing)?);
                Point {
                    x: inside.x + found.shift.x,
                    y: inside.y + found.shift.y,
                }
            }
        };
        let drags = async {
            let left = Some(MouseButton::Left);
            grip.mouse(Move::Down, left, self.mouse_at(), 1).await?;
            sleep(hand.pause(80., 200.)).await;
            grip.go_to(to, 20., &mut hand).await?;
            sleep(hand.pause(80., 200.)).await;
            grip.mouse(Move::Up, left, to, 1).await
        };
        let done = drags.await;
        self.outcome(before, spot.map(|spot| spot.named()), done)
            .await
    }
}

/// Key by key, with `Shift` where it is needed.
async fn type_out(text: &str, grip: &mut Grip<'_>, hand: &mut Hand) -> Result<(), DriveError> {
    for character in text.chars().filter(|character| *character != '\r') {
        let key = Key::of(character);
        if key.needs_shift != grip.modifiers.shift {
            grip.hold(Modifier::Shift, key.needs_shift).await?;
            sleep(hand.pause(30., 80.)).await;
        }
        let begins = Instant::now();
        let next = hand.rhythm(character);
        grip.key(&key, true).await?;
        sleep(hand.pause(25., 70.).min(next)).await;
        grip.key(&key, false).await?;
        sleep_until(begins + next).await;
    }
    if grip.modifiers.shift {
        grip.hold(Modifier::Shift, false).await?;
    }
    Ok(())
}
