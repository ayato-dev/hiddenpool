//! A quiet line to press, with its icon and words on the left: for what is always at hand but
//! seldom needed.

use std::rc::Rc;

use gpui_kit::base::Button;
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};

use super::Callback;
use super::feedback::{Hover, focus_of, focus_ring};
use crate::motion::shade;
use crate::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

/// What stands before the words.
enum Sign {
    Icon(Icon),
    /// A logo or a tile: such a line is one of a few things to pick.
    Picture(AnyElement),
}

#[derive(IntoElement)]
pub struct LineButton {
    id: ElementId,
    sign: Sign,
    label: SharedString,
    on_press: Callback,
}

impl LineButton {
    pub fn new(
        id: impl Into<ElementId>,
        icon: Icon,
        label: impl Into<SharedString>,
        on_press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self::with_sign(id, Sign::Icon(icon), label, on_press)
    }

    /// One of a few things to pick: larger, on a ground of its own, with a picture.
    pub fn pick(
        id: impl Into<ElementId>,
        picture: impl IntoElement,
        label: impl Into<SharedString>,
        on_press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        let sign = Sign::Picture(picture.into_any_element());
        Self::with_sign(id, sign, label, on_press)
    }

    fn with_sign(
        id: impl Into<ElementId>,
        sign: Sign,
        label: impl Into<SharedString>,
        on_press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            sign,
            label: label.into(),
            on_press: Rc::new(on_press),
        }
    }
}

impl RenderOnce for LineButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let hover = Hover::of(&self.id, window, cx);
        let focus = focus_of(&self.id, window, cx);
        let ring = focus_ring(&focus, metrics::RADIUS, window, cx);
        let lit = hover.is_on(cx);
        let (sign, ground, ink, height, side) = match self.sign {
            Sign::Icon(icon) => {
                let (ground, ink) = if lit {
                    (t.bg.field, t.text.primary)
                } else {
                    (t.bg.field.opacity(0.), t.text.tertiary)
                };
                let icon = Glyph::new(icon, metrics::ICON).into_any_element();
                (icon, ground, ink, metrics::TILE, px(16.))
            }
            Sign::Picture(picture) => {
                let ground = if lit { t.bg.hover } else { t.bg.field };
                (picture, ground, t.text.primary, px(64.), px(12.))
            }
        };
        let ground = shade(&self.id, "ground", ground, window, cx);
        let ink = shade(&self.id, "ink", ink, window, cx);
        let on_press = self.on_press;
        let name = self.id.to_string();
        hover
            .track(Button::new(self.id).track_focus(&focus))
            .accessibility_label(self.label.clone())
            .on_click(move |_, window, cx| on_press(window, cx))
            .relative()
            .w_full()
            .h(height)
            .rounded(metrics::RADIUS)
            .bg(ground)
            .active(|style| style.opacity(0.75))
            .child(
                div()
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || name)
                    .flex()
                    .size_full()
                    .items_center()
                    .gap(px(14.))
                    .px(side)
                    .text_role(TextRole::Body)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .child(sign)
                    .child(div().truncate().child(self.label)),
            )
            .children(ring)
    }
}
