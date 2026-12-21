//! The search cell of a page bar.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    App, Entity, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window,
    div, px,
};

use crate::{Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

/// Fills the height of the bar.
#[derive(Debug, IntoElement)]
pub struct SearchField {
    state: Entity<InputState>,
    name: SharedString,
}

impl SearchField {
    /// `name` is what a screen reader calls the field; the placeholder belongs to `state`.
    pub fn new(state: &Entity<InputState>, name: impl Into<SharedString>) -> Self {
        Self {
            state: state.clone(),
            name: name.into(),
        }
    }
}

impl RenderOnce for SearchField {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .h_full()
            .flex_1()
            .items_center()
            .gap(px(10.))
            .pl(metrics::CELL)
            .text_color(t.text.tertiary)
            .child(PixelIcon::new(Icon::Search, metrics::ICON))
            .child(
                Input::new(&self.state)
                    .large()
                    .appearance(false)
                    .cleanable(true)
                    .aria_label(self.name)
                    .text_role(TextRole::Body),
            )
    }
}
