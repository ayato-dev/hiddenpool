//! What is pressed like a button and looks like something else: a picture, a heading, a link, a
//! row with a button of its own.

use std::rc::Rc;

use gpui_kit::base::Button;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, SharedString, Styled as _, Window, div,
};

use super::Callback;
use super::feedback::{focus_of, focus_ring, is_press};
use crate::metrics;

#[derive(IntoElement)]
pub struct BareButton {
    id: ElementId,
    name: SharedString,
    face: AnyElement,
    radius: Pixels,
    on_press: Callback,
}

impl BareButton {
    /// `face` is what is seen of it, and `name` what a screen reader calls it.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        face: impl IntoElement,
        on_press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            face: face.into_any_element(),
            radius: metrics::RADIUS_SMALL,
            on_press: Rc::new(on_press),
        }
    }

    /// How round the corners of the face are: the ring of the keyboard goes along them.
    #[must_use]
    pub fn round(mut self, radius: Pixels) -> Self {
        self.radius = radius;
        self
    }
}

impl RenderOnce for BareButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = focus_of(&self.id, window, cx);
        let ring = focus_ring(&focus, self.radius, window, cx);
        let on_press = self.on_press;
        let selector = self.id.to_string();
        Button::new(self.id)
            .track_focus(&focus)
            .accessibility_label(self.name)
            .on_click(move |click, window, cx| {
                if is_press(click) {
                    on_press(window, cx);
                }
            })
            .relative()
            .flex_none()
            .child(
                div()
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || selector)
                    .w_full()
                    .child(self.face),
            )
            .children(ring)
    }
}
