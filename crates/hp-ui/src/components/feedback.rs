//! How things answer the pointer and the keyboard (07 §16.11, §16.12).

use gpui_kit::{
    App, Div, ElementId, Entity, FocusHandle, Hsla, MouseButton, Pixels,
    StatefulInteractiveElement, Styled as _, Window, div, px,
};

use crate::tokens;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Pointer {
    is_over: bool,
    is_pressed: bool,
}

/// What the pointer does to an element, remembered between frames.
pub(super) struct Hover(Entity<Pointer>);

/// The colours of an element that is left alone, lies under the pointer and is pressed.
pub(super) type Grounds = [Hsla; 3];

impl Hover {
    pub(super) fn of(id: &ElementId, window: &mut Window, cx: &mut App) -> Self {
        Self(window.use_keyed_state((id.clone(), "hover"), cx, |_, _| Pointer::default()))
    }

    pub(super) fn is_on(&self, cx: &App) -> bool {
        let now = self.0.read(cx);
        now.is_over || now.is_pressed
    }

    pub(super) fn choose(&self, [rest, over, pressed]: Grounds, cx: &App) -> Hsla {
        match *self.0.read(cx) {
            Pointer {
                is_pressed: true, ..
            } => pressed,
            Pointer { is_over: true, .. } => over,
            _ => rest,
        }
    }

    /// Makes `element` report the pointer here. GPUI takes the pointer for gone as soon as it
    /// moves with its button down, and back once the button is up: the light would blink at
    /// every press. So a press is followed here.
    pub(super) fn track<E: StatefulInteractiveElement>(&self, element: E) -> E {
        let become_ = |change: fn(&mut Pointer)| {
            let state = self.0.clone();
            move |cx: &mut App| {
                state.update(cx, |now, cx| {
                    let before = *now;
                    change(now);
                    if *now != before {
                        cx.notify();
                    }
                });
            }
        };
        let (come, gone) = (
            become_(|now| now.is_over = true),
            become_(|now| now.is_over = false),
        );
        let pressed = become_(|now| now.is_pressed = true);
        let released = become_(|now| {
            now.is_over |= now.is_pressed;
            now.is_pressed = false;
        });
        let let_go = become_(|now| {
            now.is_over &= !now.is_pressed;
            now.is_pressed = false;
        });
        element
            .on_hover(move |&over, _, cx| if over { come(cx) } else { gone(cx) })
            .capture_any_mouse_down(move |event, _, cx| {
                if event.button == MouseButton::Left {
                    pressed(cx);
                }
            })
            .capture_any_mouse_up(move |_, _, cx| released(cx))
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| let_go(cx))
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

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{
        Context, InteractiveElement as _, IntoElement, Modifiers, MouseButton, MouseMoveEvent,
        ParentElement as _, Render, TestAppContext, VisualTestContext, point,
    };

    use super::*;

    /// A square of a hundred pixels in the corner of a window, and what it has looked like.
    struct Square(Rc<RefCell<Vec<bool>>>);

    impl Render for Square {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let id = ElementId::from("square");
            let hover = Hover::of(&id, window, cx);
            self.0.borrow_mut().push(hover.is_on(cx));
            let square = div().id(id).size(px(100.));
            // Something has to press it: only what can be pressed knows of a press.
            let square = square.on_click(|_, _, _| {});
            div().size_full().child(hover.track(square))
        }
    }

    fn move_to(x: f32, held: bool, cx: &mut VisualTestContext) {
        cx.simulate_event(MouseMoveEvent {
            position: point(px(x), px(50.)),
            pressed_button: held.then_some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_press_does_not_put_the_light_out(cx: &mut TestAppContext) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let square = Square(Rc::clone(&seen));
        let (_, cx) = cx.add_window_view(|_, _| square);
        let last = || seen.borrow().last().copied();
        move_to(50., false, cx);
        assert_eq!(last(), Some(true));

        // The hand is never quite still while it presses.
        seen.borrow_mut().clear();
        let at = |x: f32| point(px(x), px(50.));
        cx.simulate_mouse_down(at(50.), MouseButton::Left, Modifiers::default());
        move_to(51., true, cx);
        cx.simulate_mouse_up(at(51.), MouseButton::Left, Modifiers::default());
        move_to(52., false, cx);
        assert!(!seen.borrow().contains(&false), "it blinked");

        // Let go of outside, it is as if it had never been touched.
        cx.simulate_mouse_down(at(52.), MouseButton::Left, Modifiers::default());
        move_to(300., true, cx);
        cx.simulate_mouse_up(at(300.), MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(last(), Some(false));
        move_to(301., false, cx);
        assert_eq!(last(), Some(false));
    }
}
