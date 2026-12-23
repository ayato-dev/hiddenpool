//! A window in the middle of the screen that belongs to a page: what a person has opened
//! there, or something new. Questions over it are dialogs of gpui-kit.

use std::rc::Rc;

use gpui_kit::component::FocusTrapElement as _;
use gpui_kit::{
    AnchoredPositionMode, AnyElement, App, BoxShadow, ElementId, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, anchored,
    black, div, point, px,
};

use super::Callback;
use super::feedback::focus_of;
use super::window_bar::drags_window;
use crate::motion::arrival;
use crate::{metrics, tokens};

/// Children stand one below the other. The window is as high as they are, up to the height of
/// the screen; the child that may be cut has to scroll. The keyboard stays inside until the
/// window is closed.
#[derive(IntoElement)]
pub struct Middle {
    id: SharedString,
    name: SharedString,
    width: Pixels,
    close: Callback,
    children: Vec<AnyElement>,
}

impl Middle {
    /// `name` is what a screen reader calls the window. `close` is what Escape and a press
    /// beside the window do.
    pub fn new(
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            width: metrics::WINDOW,
            close: Rc::new(close),
            children: Vec::new(),
        }
    }

    #[must_use]
    pub fn wide(mut self) -> Self {
        self.width = metrics::WINDOW_WIDE;
        self
    }
}

impl ParentElement for Middle {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// Brings the keyboard into a window that has just appeared, unless a field in it has it.
fn enter(id: &ElementId, focus: &FocusHandle, window: &mut Window, cx: &mut App) {
    let entered = window.use_keyed_state((id.clone(), "entered"), cx, |_, _| false);
    if entered.update(cx, |entered, _| std::mem::replace(entered, true)) {
        return;
    }
    let focus = focus.clone();
    // What lies in the window is known only after it has been drawn.
    window.defer(cx, move |window, cx| {
        if !focus.contains_focused(window, cx) {
            window.focus(&focus, cx);
        }
    });
}

/// The shadow of what floats in the middle of the screen.
fn shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: black().opacity(0.24),
        offset: point(px(0.), px(24.)),
        blur_radius: px(70.),
        spread_radius: px(0.),
        inset: false,
    }]
}

impl RenderOnce for Middle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let screen = window.viewport_size();
        let arrived = arrival(self.id.clone(), window, cx);
        let id = ElementId::from(self.id);
        let focus = focus_of(&id, window, cx);
        enter(&id, &focus, window, cx);
        let (beside, escape) = (Rc::clone(&self.close), self.close);
        let card = div()
            .id(id.clone())
            .role(Role::Dialog)
            .aria_label(self.name)
            .occlude()
            // A press inside is not a press beside it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    escape(window, cx);
                    cx.stop_propagation();
                }
            })
            .relative()
            .top(px(16. * (1. - arrived)))
            .flex()
            .flex_col()
            .w(self.width)
            .max_w_full()
            .max_h_full()
            .rounded(metrics::RADIUS_WINDOW)
            .bg(t.bg.island)
            .shadow(shadow())
            .children(self.children)
            .focus_trap((id, "trap"), &focus);
        anchored()
            .position(point(px(0.), px(0.)))
            .position_mode(AnchoredPositionMode::Window)
            .child(
                div()
                    .occlude()
                    .w(screen.width)
                    .h(screen.height)
                    .p(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(t.bg.scrim)
                    .opacity(arrived)
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| beside(window, cx))
                    .child(
                        drags_window(div())
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(20.)),
                    )
                    .child(card),
            )
    }
}
