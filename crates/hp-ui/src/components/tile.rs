//! A coloured square with an icon: the sign of a section, a setting, a kind of thing. People
//! remember where something is by its colour before they read its name.

use gpui_kit::{
    App, IntoElement, ParentElement as _, Pixels, RenderOnce, Styled as _, Window, div,
};

use crate::{Glyph, Icon, Tone, metrics, tokens};

#[derive(Debug, IntoElement)]
pub struct Tile {
    icon: Icon,
    tone: Tone,
    size: Pixels,
    full: bool,
    /// How much larger the icon is than usual, for a place under the pointer.
    swell: f32,
}

impl Tile {
    #[must_use]
    pub fn new(icon: Icon, tone: Tone) -> Self {
        Self {
            icon,
            tone,
            size: metrics::TILE,
            full: false,
            swell: 1.,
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

    #[must_use]
    pub(super) fn swell(mut self, swell: f32) -> Self {
        self.swell = swell;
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
        div()
            .flex()
            .flex_none()
            .size(self.size)
            .items_center()
            .justify_center()
            // One corner is rounder than the rest: this is how a sign differs from a button.
            .rounded(self.size * 0.25)
            .rounded_tr(self.size * 0.42)
            .bg(ground)
            .text_color(icon)
            .child(Glyph::new(self.icon, self.size * 0.5 * self.swell))
    }
}
