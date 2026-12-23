//! How things answer the pointer and the keyboard (07 §16.11, §16.12).

use gpui_kit::{
    App, Div, ElementId, Entity, FocusHandle, Pixels, StatefulInteractiveElement, Styled as _,
    Window, div, px,
};

use crate::tokens;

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

/// The focus handle an element keeps between frames.
pub(super) fn focus_of(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone()
}

/// The ring round a focused element. It shows only when the person works with the keyboard.
pub(super) fn focus_ring(
    focus: &FocusHandle,
    radius: Pixels,
    window: &Window,
    cx: &App,
) -> Option<Div> {
    (focus.is_focused(window) && window.last_input_was_keyboard()).then(|| ring(radius, cx))
}

/// The ring itself.
pub(super) fn ring(radius: Pixels, cx: &App) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(radius)
        .border(px(2.))
        .border_color(tokens(cx).line.focus)
}
