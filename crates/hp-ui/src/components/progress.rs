//! The line that tells how far something is.

use gpui_kit::{
    App, IntoElement, ParentElement as _, RenderOnce, Styled as _, Window, div, relative,
};

use crate::{metrics, tokens};

/// As wide as its parent.
#[derive(IntoElement)]
pub struct Progress(f32);

impl Progress {
    /// From 0 to 1.
    #[must_use]
    pub fn new(share: f32) -> Self {
        Self(share)
    }
}

impl RenderOnce for Progress {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let line = || div().h(metrics::PROGRESS).rounded(metrics::PROGRESS / 2.);
        let done = line().w(relative(self.0)).bg(t.accent.fill);
        line().flex_none().bg(t.bg.hover).child(done)
    }
}
