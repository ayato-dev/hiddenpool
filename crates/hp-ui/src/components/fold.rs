//! A line of a form that opens and closes the lines below it.

use std::rc::Rc;

use gpui_kit::base::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window,
    div, px,
};

use super::Callback;
use super::feedback::{Hover, focus_frame, focus_of};
use crate::{Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

/// Stands among the lines of [`super::form::FormRow`] and looks like one of them.
#[derive(IntoElement)]
pub struct Fold {
    id: ElementId,
    name: SharedString,
    value: SharedString,
    open: bool,
    on_toggle: Callback,
}

impl Fold {
    /// `value` sums up what the lines below say.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        value: impl Into<SharedString>,
        open: bool,
        on_toggle: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            value: value.into(),
            open,
            on_toggle: Rc::new(on_toggle),
        }
    }
}

impl RenderOnce for Fold {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let hover = Hover::of(&self.id, window, cx);
        let focus = focus_of(&self.id, window, cx);
        let frame = focus_frame(&focus, window, cx);
        let lit = hover.is_on(cx);
        let on_toggle = self.on_toggle;
        let icon = if self.open { Icon::Up } else { Icon::Down };
        hover
            .track(Button::new(self.id).track_focus(&focus))
            .accessibility_label(format!("{}: {}", self.name, self.value))
            .on_click(move |_, window, cx| on_toggle(window, cx))
            .relative()
            .flex()
            .w_full()
            .h(metrics::FORM_ROW)
            .items_center()
            .border_b_1()
            .border_color(t.line.cell)
            .text_role(TextRole::Body)
            .when(lit, |this| this.bg(t.bg.hover))
            .child(
                div()
                    .flex_none()
                    .w(metrics::FORM_NAME)
                    .pl(metrics::CELL)
                    .text_color(t.text.tertiary)
                    .child(self.name),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(12.))
                    .truncate()
                    .child(self.value),
            )
            .child(
                div()
                    .flex_none()
                    .pr(px(12.))
                    .text_color(t.text.tertiary)
                    .child(PixelIcon::new(icon, metrics::ICON_SMALL)),
            )
            .children(frame)
    }
}
