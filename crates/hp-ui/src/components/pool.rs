//! The pool itself: rows of masked beasts round the mark of HiddenPool. They sleep, and wake up
//! one after another as something goes on. The installer shows it instead of a line that grows.

use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, Styled as _, Window, div,
};

use super::feedback::Hover;
use crate::{Mark, Picture, Portrait, metrics};

const COLUMNS: usize = 9;
const ROWS: usize = 3;
/// The mark lies in the middle and is always awake.
const MIDDLE: usize = COLUMNS * ROWS / 2;
const BEASTS: usize = COLUMNS * ROWS - 1;
/// Has no divisor in common with [`BEASTS`], so every beast gets a turn of its own and
/// neighbours do not wake up one after another.
const STRIDE: usize = 7;

#[derive(Debug, IntoElement)]
pub struct Pool {
    awake: f32,
    size: Pixels,
}

impl Pool {
    /// `awake`: how many of them, from 0 to 1.
    #[must_use]
    pub fn new(awake: f32) -> Self {
        Self {
            awake,
            size: metrics::PICTURE,
        }
    }

    /// The side of one beast.
    #[must_use]
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }
}

/// Whether the beast at `place` is one of the first `share` to wake up.
fn is_awake(place: usize, share: f32) -> bool {
    let beast = if place < MIDDLE { place } else { place - 1 };
    let turn = beast * STRIDE % BEASTS;
    #[allow(clippy::cast_precision_loss, reason = "there are a few beasts")]
    let turn = (turn + 1) as f32 / BEASTS as f32;
    turn <= share
}

impl RenderOnce for Pool {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let gap = self.size * 0.24;
        let mut beast = |place: usize| -> AnyElement {
            if place == MIDDLE {
                return Mark::new(self.size).into_any_element();
            }
            let id = ElementId::NamedInteger("beast-of-the-pool".into(), place as u64);
            let hover = Hover::of(&id, window, cx);
            let is_awake = is_awake(place, self.awake) || hover.is_on(cx);
            let picture = Picture::from_id(&format!("pool-{place}"));
            let portrait = Portrait::new(picture, self.size).awake(is_awake);
            hover
                .track(div().id(id).flex_none().child(portrait))
                .into_any_element()
        };
        let rows: Vec<_> = (0..ROWS)
            .map(|row| {
                let places = row * COLUMNS..(row + 1) * COLUMNS;
                let beasts: Vec<_> = places.map(&mut beast).collect();
                div().flex().gap(gap).children(beasts)
            })
            .collect();
        div().flex().flex_none().flex_col().gap(gap).children(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_beast_wakes_up_once_and_none_too_early() {
        let places = || (0..COLUMNS * ROWS).filter(|place| *place != MIDDLE);
        let count = |share| places().filter(|place| is_awake(*place, share)).count();
        assert_eq!(
            [0., 0.5, 1.].map(count),
            [0, BEASTS / 2, BEASTS],
            "as many as the share says"
        );
    }
}
