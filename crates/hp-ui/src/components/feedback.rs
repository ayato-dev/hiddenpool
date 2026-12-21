//! How a cell answers the pointer and the keyboard (07 §16.11, §16.12).

use std::time::Duration;

use gpui_kit::base::{Transition, transition};
use gpui_kit::{
    App, Div, ElementId, Entity, FocusHandle, StatefulInteractiveElement, Styled as _, Window, div,
    px, relative,
};

use crate::tokens;

const COVER_IN: Duration = Duration::from_millis(120);
const COVER_STEPS: f32 = 6.;

/// Whether the pointer rests on an element, remembered between frames.
pub(super) struct Hover(Entity<bool>);

impl Hover {
    pub(super) fn of(id: &ElementId, window: &mut Window, cx: &mut App) -> Self {
        Self(window.use_keyed_state((id.clone(), "hover"), cx, |_, _| false))
    }

    pub(super) fn is_on(&self, cx: &App) -> bool {
        *self.0.read(cx)
    }

    /// Makes `element` report the pointer here.
    pub(super) fn track<E: StatefulInteractiveElement>(&self, element: E) -> E {
        let state = self.0.clone();
        element.on_hover(move |&over, _, cx| {
            state.update(cx, |now, cx| {
                *now = over;
                cx.notify();
            });
        })
    }
}

/// A layer that covers its cell from the left in a few steps while `on`, and leaves at once.
pub(super) fn cover(id: &ElementId, on: bool, window: &mut Window, cx: &mut App) -> Div {
    let policy = Transition::new(if on { COVER_IN } else { Duration::ZERO })
        .ease(|progress| (progress * COVER_STEPS).ceil() / COVER_STEPS);
    let share = transition(
        (id.clone(), "cover"),
        if on { 1.0_f32 } else { 0. },
        policy,
        window,
        cx,
    );
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .w(relative(share))
        .bg(tokens(cx).accent.fill)
}

/// The focus handle an element keeps between frames.
pub(super) fn focus_of(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone()
}

/// The frame of a focused cell. It lies inside the cell because its neighbours leave no room
/// outside, and shows only when the person works with the keyboard.
pub(super) fn focus_frame(focus: &FocusHandle, window: &Window, cx: &App) -> Option<Div> {
    (focus.is_focused(window) && window.last_input_was_keyboard()).then(|| {
        div()
            .absolute()
            .inset_0()
            .border(px(2.))
            .border_color(tokens(cx).line.focus)
    })
}
