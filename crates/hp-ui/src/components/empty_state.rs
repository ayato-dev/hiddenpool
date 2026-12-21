//! A page with nothing on it yet: what will be here, one simple sentence, and the water with a
//! lane rope at the bottom (07 §2.3).

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, SharedString, Styled as _, Window,
    div, px,
};

use crate::water::Water;
use crate::{TextRole, TextStyled as _, metrics, tokens};

/// Fills the rest of the page. Children are the buttons.
#[derive(IntoElement)]
pub struct EmptyState {
    title: SharedString,
    hint: SharedString,
    actions: Vec<AnyElement>,
}

impl EmptyState {
    pub fn new(title: impl Into<SharedString>, hint: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            hint: hint.into(),
            actions: Vec::new(),
        }
    }
}

impl ParentElement for EmptyState {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.actions.extend(elements);
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .relative()
            .flex_1()
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(metrics::WATER)
                    .child(Water::new("page-water").rope()),
            )
            .child(
                div()
                    .relative()
                    .max_w(px(560.))
                    .pt(px(110.))
                    .px(metrics::PAGE)
                    .child(
                        div()
                            .text_role(TextRole::Lead)
                            .text_color(t.text.primary)
                            .child(self.title),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .mb(px(22.))
                            .text_role(TextRole::Body)
                            .text_color(t.text.secondary)
                            .child(self.hint),
                    )
                    .children(self.actions),
            )
    }
}
