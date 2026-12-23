//! A coloured square with an icon: the sign of a section, a setting, a kind of thing. People
//! remember where something is by its colour before they read its name. Its corners are stairs
//! of pixels, like everything else that is drawn here: the beasts and the flags.

use gpui_kit::{
    App, Hsla, IntoElement, ParentElement as _, Pixels, RenderOnce, Styled as _, Window, canvas,
    div, px,
};

use crate::pixels::{self, Run};
use crate::{Glyph, Icon, Tone, metrics, tokens};

/// One pixel. The sizes of tiles are whole numbers of them.
const PIXEL: Pixels = px(4.);
/// Pixels taken from the first row at each corner; from the second one less.
const CUT: u8 = 2;

fn shape(side: u8, color: Hsla) -> impl Iterator<Item = Run> {
    (0..side).map(move |row| {
        let cut = CUT.saturating_sub(row.min(side - 1 - row));
        (cut, row, side - 2 * cut, color)
    })
}

#[derive(Debug, IntoElement)]
pub struct Tile {
    icon: Icon,
    tone: Tone,
    size: Pixels,
    full: bool,
}

impl Tile {
    #[must_use]
    pub fn new(icon: Icon, tone: Tone) -> Self {
        Self {
            icon,
            tone,
            size: metrics::TILE,
            full: false,
        }
    }

    #[must_use]
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }

    /// The whole colour instead of a hint of it: this is where the person is.
    #[must_use]
    pub fn full(mut self, full: bool) -> Self {
        self.full = full;
        self
    }
}

impl RenderOnce for Tile {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (ground, icon) = if self.full {
            self.tone.full()
        } else {
            self.tone.quiet(tokens(cx))
        };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a tile is some ten pixels wide"
        )]
        let side = (self.size / PIXEL).round() as u8;
        let paint = move |bounds, (), window: &mut Window, _: &mut App| {
            pixels::paint(bounds, side, shape(side, ground), window);
        };
        div()
            .relative()
            .flex()
            .flex_none()
            .size(self.size)
            .items_center()
            .justify_center()
            .text_color(icon)
            .child(canvas(|_, _, _| (), paint).absolute().inset_0())
            .child(Glyph::new(self.icon, self.size * 0.5))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::black;

    use super::*;

    #[test]
    fn the_corners_are_stairs_and_the_middle_is_whole() {
        let rows: Vec<_> = shape(9, black())
            .map(|(from, _, long, _)| (from, long))
            .collect();
        assert_eq!(rows[..3], [(2, 5), (1, 7), (0, 9)]);
        assert!(rows.iter().eq(rows.iter().rev()), "{rows:?}");
        for size in [metrics::TILE_SMALL, metrics::TILE, metrics::TILE_LARGE] {
            assert_eq!((size / PIXEL).fract(), 0., "{size:?}");
        }
    }
}
