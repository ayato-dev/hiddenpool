//! A switch (07 §16.9). Its slider travels, so one sees what has changed.

use gpui_kit::base::Switch as BaseSwitch;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div, px,
};

use super::feedback::{focus_of, focus_ring};
use super::form::{Field, Ground, Place};
use crate::motion::{shade, travel};
use crate::tokens;

const WIDTH: f32 = 50.;
const SLIDER: f32 = 22.;
const SPACE: f32 = 4.;

type OnChange = Box<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    name: SharedString,
    on: bool,
    on_change: OnChange,
}

impl Switch {
    /// `name` is what a screen reader calls the switch: the name of its setting.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        on: bool,
        on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            on,
            on_change: Box::new(on_change),
        }
    }
}

impl Field for Switch {
    fn placed(self, place: Place) -> AnyElement {
        Ground::new(place, self).split().into_any_element()
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let on = self.on;
        let focus = focus_of(&self.id, window, cx);
        let end = if on { WIDTH - SLIDER - 2. * SPACE } else { 0. };
        let at = travel(&self.id, "slider", end, window, cx);
        let track = if on { t.accent.fill } else { t.bg.pressed };
        let track = shade(&self.id, "track", track, window, cx);
        let slider = if on { t.accent.on } else { t.line.control };
        let slider = shade(&self.id, "knob", slider, window, cx);
        let radius = px(SLIDER / 2. + SPACE);
        let ring = focus_ring(&focus, radius + px(4.), window, cx).map(|ring| ring.inset(px(-4.)));
        let on_change = self.on_change;
        let selector = self.id.to_string();
        BaseSwitch::new(self.id)
            .checked(on)
            .accessibility_label(self.name)
            .track_focus(&focus)
            .on_change(move |next, _, window, cx| on_change(next, window, cx))
            .relative()
            .flex_none()
            .w(px(WIDTH))
            .h(px(SLIDER + 2. * SPACE))
            .rounded(radius)
            .bg(track)
            .child(
                div()
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || selector)
                    .absolute()
                    .top(px(SPACE))
                    .left(px(SPACE + at))
                    .size(px(SLIDER))
                    .rounded(px(SLIDER / 2.))
                    .bg(slider),
            )
            .children(ring)
    }
}
