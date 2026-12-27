//! A line of a form that opens and closes the lines below it.

use std::rc::Rc;

use gpui_kit::base::Button;
use gpui_kit::{
    App, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div, px,
};

use super::Callback;
use super::feedback::{Hover, focus_of, focus_ring};
use crate::motion::shade;
use crate::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

/// Stands among the lines of [`super::form::FormRow`] and leads to more of them.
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
        let ring = focus_ring(&focus, metrics::RADIUS, window, cx);
        let ground = hover.choose([t.bg.field, t.bg.hover, t.bg.pressed], cx);
        let ground = shade(&self.id, "ground", ground, window, cx);
        let on_toggle = self.on_toggle;
        let selector = self.id.to_string();
        let icon = if self.open { Icon::Up } else { Icon::Down };
        hover
            .track(Button::new(self.id).track_focus(&focus))
            .accessibility_label(format!("{}: {}", self.name, self.value))
            .on_click(move |_, window, cx| on_toggle(window, cx))
            .relative()
            .flex()
            .flex_none()
            .w_full()
            .h(metrics::CONTROL)
            .items_center()
            .gap(px(12.))
            .px(metrics::FIELD_SPACE)
            .rounded(metrics::RADIUS)
            .bg(ground)
            .text_role(TextRole::Body)
            .child(
                div()
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || selector)
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.name),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .text_color(t.text.tertiary)
                    .child(self.value),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(t.text.tertiary)
                    .child(Glyph::new(icon, metrics::ICON_SMALL)),
            )
            .children(ring)
    }
}
