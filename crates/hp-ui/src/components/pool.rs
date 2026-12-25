//! The pool itself: a crowd of masked beasts round the mark of HiddenPool. They sleep, and wake
//! up one after another as something goes on. The installer shows it above the line that grows.

use std::time::{Duration, Instant};

use gpui_kit::{
    App, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, StatefulInteractiveElement as _, Styled as _, Task, Window, div, px,
};

use super::crowd::{self, BEAT, COLUMNS, Crowd, Idle, Look, MARK, MEMBERS, ROWS};
use crate::{Mark, Portrait};

pub use super::crowd::Mood;

const SIDE: Pixels = px(44.);

#[derive(Debug, IntoElement)]
pub struct Pool {
    share: f32,
    size: Pixels,
    mood: Mood,
    is_still: bool,
}

impl Pool {
    /// `share`: how many of them are awake, from 0 to 1.
    #[must_use]
    pub fn new(share: f32) -> Self {
        Self {
            share,
            size: SIDE,
            mood: Mood::Calm,
            is_still: false,
        }
    }

    /// The side of one beast.
    #[must_use]
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }

    #[must_use]
    pub fn mood(mut self, mood: Mood) -> Self {
        self.mood = mood;
        self
    }

    /// Nobody moves: for a picture.
    #[must_use]
    pub fn still(mut self) -> Self {
        self.is_still = true;
        self
    }
}

/// The crowd in time.
struct Life {
    began: Instant,
    crowd: Crowd,
    mood: Mood,
    beat: usize,
    _beats: Task<()>,
}

impl Life {
    fn new(awake: usize, cx: &mut Context<Self>) -> Self {
        let beats = cx.spawn(async move |life, cx| {
            loop {
                cx.background_executor().timer(BEAT).await;
                if life.update(cx, Self::go_on).is_err() {
                    break;
                }
            }
        });
        Self {
            began: cx.background_executor().now(),
            crowd: Crowd::new(awake),
            mood: Mood::Calm,
            beat: 0,
            _beats: beats,
        }
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        let before = Idle::at(self.beat, self.mood);
        self.beat += 1;
        if Idle::at(self.beat, self.mood) != before {
            cx.notify();
        }
    }

    fn now(&self, cx: &App) -> Duration {
        cx.background_executor().now().duration_since(self.began)
    }

    /// Takes over what the pool is told now.
    fn follow(&mut self, awake: usize, mood: Mood, now: Duration) {
        self.crowd.wake(awake, now);
        if std::mem::replace(&mut self.mood, mood) != mood && mood == Mood::Glad {
            self.crowd.cheer(now);
        }
    }

    fn point(&mut self, place: usize, is_over: bool, cx: &mut Context<Self>) {
        // The pointer comes to the next one before it leaves the last.
        if is_over || self.crowd.is_pointed(place) {
            let now = self.now(cx);
            self.crowd.point(is_over.then_some(place), now);
            cx.notify();
        }
    }
}

/// Sizes in a pool whose beasts are `side` wide.
#[derive(Clone, Copy)]
struct Places {
    side: Pixels,
    /// From one beast to the next. Whole, so that no edge is blurred.
    step: Pixels,
}

impl Places {
    fn new(side: Pixels) -> Self {
        Self {
            side,
            step: (side * 1.27).round(),
        }
    }

    fn length(self, count: u8) -> Pixels {
        self.step * f32::from(count - 1) + self.side
    }

    /// Something `span` beasts wide at a place, as it looks now.
    fn put(self, (column, row): (u8, u8), span: u8, look: Look) -> Div {
        let height = self.side * look.height;
        div()
            .absolute()
            .left(self.step * f32::from(column))
            .top(self.step * f32::from(row) - height)
            .size(self.length(span))
            .opacity(look.opacity)
    }
}

impl RenderOnce for Pool {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let awake = crowd::awake_of(self.share);
        let places = Places::new(self.size);
        let pool = div()
            .relative()
            .flex_none()
            .w(places.length(COLUMNS))
            .h(places.length(ROWS));
        let mark_at = ((COLUMNS - MARK) / 2, (ROWS - MARK) / 2);
        // The largest that leaves its neighbours some air and keeps its pixels square.
        let mark_side = (places.length(MARK) * 0.092).floor() * 10.;
        let mark = |look, idle: Idle| {
            let mark = Mark::new(mark_side)
                .awake(idle.mark_is_awake)
                .looks_right(idle.mark_looks_right);
            places
                .put(mark_at, MARK, look)
                .flex()
                .items_center()
                .justify_center()
                .child(mark)
        };
        let beast = |place: usize, look: Look, is_awake| {
            let member = &MEMBERS[place];
            places
                .put((member.column, member.row), 1, look)
                .child(Portrait::new(member.picture, self.size).awake(is_awake))
        };

        if self.is_still || cx.reduce_motion() {
            let beasts = (0..MEMBERS.len()).map(|place| {
                let look = Look::still(place < awake);
                beast(place, look, look.is_awake)
            });
            return pool
                .child(mark(Look::still(true), Idle::still(self.mood)))
                .children(beasts);
        }

        let life = window.use_keyed_state("life-of-the-pool", cx, |_, cx| Life::new(awake, cx));
        let now = life.read(cx).now(cx);
        life.update(cx, |life, _| life.follow(awake, self.mood, now));
        let Life {
            crowd, beat, mood, ..
        } = life.read(cx);
        if crowd.moves(now) {
            window.request_animation_frame();
        }
        let idle = Idle::at(*beat, *mood);
        let beasts = (0..MEMBERS.len()).map(|place| {
            let look = crowd.look(place, now);
            let is_awake = if look.is_awake {
                idle.blinks != Some(place)
            } else {
                idle.peeks == Some(place)
            };
            let life = life.clone();
            beast(place, look, is_awake)
                .id(ElementId::NamedInteger("beast".into(), place as u64))
                .on_hover(move |&is_over, _, cx| {
                    life.update(cx, |life, cx| life.point(place, is_over, cx));
                })
        });
        pool.child(mark(crowd.mark(now), idle)).children(beasts)
    }
}
