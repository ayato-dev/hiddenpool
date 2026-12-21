//! A square switch (07 §16.9). Its slider jumps in steps, like everything drawn in pixels.

use std::time::Duration;

use gpui_kit::base::{Switch as BaseSwitch, Transition, transition};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window,
    div, px,
};

use super::feedback::{focus_frame, focus_of};
use crate::tokens;

const JUMP: Duration = Duration::from_millis(90);
const STEPS: f32 = 3.;
/// How far the slider travels: the track without the slider and the space around it.
const TRAVEL: f32 = 46. - 16. - 8.;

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

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let on = self.on;
        let focus = focus_of(&self.id, window, cx);
        let at = transition(
            (self.id.clone(), "slider"),
            if on { TRAVEL } else { 0. },
            Transition::new(JUMP).ease(|progress| (progress * STEPS).ceil() / STEPS),
            window,
            cx,
        );
        let frame = focus_frame(&focus, window, cx).map(|frame| frame.inset(px(-4.)));
        let on_change = self.on_change;
        BaseSwitch::new(self.id)
            .checked(on)
            .accessibility_label(self.name)
            .track_focus(&focus)
            .on_change(move |next, _, window, cx| on_change(next, window, cx))
            .relative()
            .flex_none()
            .w(px(46.))
            .h(px(24.))
            .map(|this| {
                if on {
                    this.bg(t.bg.inverse)
                } else {
                    this.border(px(2.)).border_color(t.line.control)
                }
            })
            .child(
                div()
                    .absolute()
                    .top(px(if on { 4. } else { 2. }))
                    .left(px(if on { 4. } else { 2. } + at))
                    .size(px(16.))
                    .bg(if on { t.accent.fill } else { t.line.control }),
            )
            .children(frame)
    }
}
