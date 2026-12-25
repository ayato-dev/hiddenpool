//! The search of a page.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, BoxShadow, Entity, Focusable as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, Styled as _, Window, div, point, px,
};

use crate::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

/// Lies on the ground between the islands.
#[derive(Debug, IntoElement)]
pub struct SearchField {
    state: Entity<InputState>,
    name: SharedString,
    cross: bool,
}

impl SearchField {
    /// `name` is what a screen reader calls the field; the placeholder belongs to `state`.
    pub fn new(state: &Entity<InputState>, name: impl Into<SharedString>) -> Self {
        Self {
            state: state.clone(),
            name: name.into(),
            cross: true,
        }
    }

    /// Without the cross that empties the field: there is one beside it already.
    #[must_use]
    pub fn without_cross(mut self) -> Self {
        self.cross = false;
        self
    }
}

impl RenderOnce for SearchField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let focused = self.state.focus_handle(cx).is_focused(window);
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .h(metrics::CONTROL)
            .items_center()
            .gap(px(4.))
            .pl(px(16.))
            .pr(px(6.))
            .rounded(metrics::RADIUS)
            .bg(t.bg.island)
            .text_color(if focused {
                t.text.primary
            } else {
                t.text.tertiary
            })
            .when(focused, |this| {
                this.shadow(vec![BoxShadow {
                    color: t.accent.fill.opacity(0.22),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: metrics::GLOW,
                    inset: false,
                }])
            })
            .child(Glyph::new(Icon::Search, metrics::ICON))
            .child(
                Input::new(&self.state)
                    .large()
                    .appearance(false)
                    .cleanable(self.cross)
                    .aria_label(self.name)
                    .text_role(TextRole::Body),
            )
    }
}
