//! The head of a page: its name on the left, search and the one main button on the right
//! (07 §2.1).

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, Role, SharedString, Styled as _,
    TestSupportExt as _, Window, div, px,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use crate::{TextRole, TextStyled as _, metrics, tokens};

#[derive(IntoElement)]
pub struct PageHeader {
    title: SharedString,
    trailing: Vec<AnyElement>,
}

impl PageHeader {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            trailing: Vec::new(),
        }
    }
}

/// Children go to the right side.
impl ParentElement for PageHeader {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.trailing.extend(elements);
    }
}

impl RenderOnce for PageHeader {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(16.))
            .min_h(px(44.))
            .px(metrics::PAGE)
            .pt(px(4.))
            .child(
                div()
                    .id("page-title")
                    .test_support()
                    .role(Role::Heading)
                    .aria_label(self.title.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_role(TextRole::Title)
                    .text_color(tokens(cx).text.primary)
                    .child(self.title),
            )
            .children(self.trailing)
    }
}
