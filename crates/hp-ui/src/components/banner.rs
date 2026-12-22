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
            .bg(if self.warns { t.signal.bg } else { t.bg.cell })
            .text_color(t.text.primary)
            .children((!self.warns).then(|| div().flex_none().w(px(6.)).bg(t.accent.fill)))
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
                    .child(PixelIcon::new(self.icon, metrics::ICON))
                    .child(div().flex_1().min_w_0().child(self.text)),
            )
            .children(self.actions)
    }
}
