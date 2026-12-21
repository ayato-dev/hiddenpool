//! A message above the page about something that stays true until it is dealt with (07 §15).

use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::{Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

/// Children are the actions on the right.
#[derive(IntoElement)]
pub struct Banner {
    id: SharedString,
    text: SharedString,
    actions: Vec<AnyElement>,
}

impl Banner {
    pub fn new(id: impl Into<SharedString>, text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            actions: Vec::new(),
        }
    }
}

impl ParentElement for Banner {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.actions.extend(elements);
    }
}

impl RenderOnce for Banner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .id(self.id)
            .role(Role::Alert)
            .aria_label(self.text.clone())
            .flex()
            .flex_none()
            .min_h(metrics::SECTION_BAR)
            .border_b_1()
            .border_color(t.line.cell)
            .bg(t.signal.bg)
            .text_color(t.text.primary)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(16.))
                    .px(metrics::CELL)
                    .py(px(12.))
                    .text_role(TextRole::Body)
                    .child(PixelIcon::new(Icon::Alert, metrics::ICON))
                    .child(div().flex_1().min_w_0().child(self.text)),
            )
            .children(self.actions)
    }
}
