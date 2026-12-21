//! A message above the page about something that stays true until it is dealt with (07 §15).

use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::assets::icon;
use crate::{TextRole, TextStyled as _, metrics, tokens};

/// Children are the buttons, at most two.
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
            .items_center()
            .gap(px(12.))
            .mx(metrics::PAGE)
            .mb(px(12.))
            .px(px(16.))
            .py(px(12.))
            .rounded(metrics::RADIUS_LARGE)
            .bg(t.signal.bg)
            .child(icon(IconName::TriangleAlert, metrics::ICON, t.signal.fg))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_role(TextRole::Body)
                    .text_color(t.text.primary)
                    .child(self.text),
            )
            .children(self.actions)
    }
}
