//! A message above the page about something that stays true until it is dealt with (07 §15).

use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::motion::arrive;
use crate::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

/// Children are the actions on the right.
#[derive(IntoElement)]
pub struct Banner {
    id: SharedString,
    text: SharedString,
    /// Something is wrong, unlike a question.
    warns: bool,
    icon: Icon,
    actions: Vec<AnyElement>,
}

impl Banner {
    pub fn new(id: impl Into<SharedString>, text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            warns: true,
            icon: Icon::Alert,
            actions: Vec::new(),
        }
    }

    /// Nothing is wrong: somebody waits for an answer.
    #[must_use]
    pub fn calm(mut self, icon: Icon) -> Self {
        (self.warns, self.icon) = (false, icon);
        self
    }
}

impl ParentElement for Banner {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.actions.extend(elements);
    }
}

impl RenderOnce for Banner {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (ground, icon) = if self.warns {
            (t.signal.bg, t.signal.fg)
        } else {
            (t.bg.island, t.text.primary)
        };
        let id = SharedString::from(format!("{}-banner", self.id));
        let banner = div()
            .id(self.id)
            .role(Role::Alert)
            .aria_label(self.text.clone())
            .flex()
            .flex_none()
            .min_h(metrics::BAR)
            .items_center()
            .gap(px(8.))
            .pl(px(20.))
            // Its buttons are as far from the end as from the top and the bottom.
            .pr((metrics::BAR - metrics::CONTROL_SMALL) / 2.)
            .py(px(8.))
            .rounded(metrics::RADIUS_ISLAND)
            .bg(ground)
            .text_role(TextRole::Body)
            .text_color(t.text.primary)
            .child(
                div()
                    .flex_none()
                    .mr(px(6.))
                    .text_color(icon)
                    .child(Glyph::new(self.icon, metrics::ICON)),
            )
            .child(div().flex_1().min_w_0().child(self.text))
            .children(self.actions);
        arrive(banner, id, window, cx)
    }
}
