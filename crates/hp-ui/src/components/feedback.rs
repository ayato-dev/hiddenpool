//! How things answer the pointer and the keyboard (07 §16.11, §16.12).

use gpui_kit::{
    App, BoxShadow, ClickEvent, Div, ElementId, Entity, FocusHandle, Hsla, MouseButton, Pixels,
    Point, StatefulInteractiveElement, Styled as _, Window, black, div, point, px,
};

use crate::{Tokens, metrics, tokens};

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
    /// moves with its button down, and looks for it again with the first picture after the button
    /// is up: the light would blink at every press. So a press is followed here, and lasts until
    /// that picture. What the pointer is over is known to GPUI alone: something may have opened
    /// over the element meanwhile.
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
        let let_go = become_(|now| now.is_pressed = false);
        let released = let_go.clone();
        let state = self.0.clone();
        element
            .on_hover(move |&over, _, cx| if over { come(cx) } else { gone(cx) })
            .capture_any_mouse_down(move |event, _, cx| {
                if event.button == MouseButton::Left {
                    pressed(cx);
                }
            })
            .capture_any_mouse_up(move |_, window, cx| {
                if state.read(cx).is_pressed {
                    after_drawing(window, released.clone());
                }
            })
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| let_go(cx))
    }
}

/// Runs `act` when the window has been drawn once more.
fn after_drawing(window: &mut Window, act: impl FnOnce(&mut App) + 'static) {
    window.refresh();
    // The first of them comes before the drawing, the second after it.
    window.on_next_frame(move |window, _| window.on_next_frame(move |_, cx| act(cx)));
}

/// Whether a click is a press of its own. The second half of a double click would undo the first
/// one, do it twice, or fall on what has just come to the same place.
pub(super) fn is_press(click: &ClickEvent) -> bool {
    click.click_count() < 2
}

/// The focus handle an element keeps between frames.
pub(super) fn focus_of(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone()
}

/// The glow round a field the person types in.
pub(super) fn glow(t: &Tokens) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: t.accent.fill.opacity(0.22),
        offset: Point::default(),
        blur_radius: px(0.),
        spread_radius: metrics::GLOW,
        inset: false,
    }]
}

/// The shadow of what floats over the page.
pub(super) fn floating(below: Pixels, blur: Pixels) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: black().opacity(0.26),
        offset: point(px(0.), below),
        blur_radius: blur,
        spread_radius: px(0.),
        inset: false,
    }]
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
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gpui_kit::{
        Context, InteractiveElement as _, IntoElement, Modifiers, MouseButton, MouseDownEvent,
        MouseMoveEvent, MouseUpEvent, ParentElement as _, Render, TestAppContext,
        VisualTestContext, point,
    };

    use super::*;
    use crate::Icon;
    use crate::components::action::{Action, ActionLook};
    use crate::components::icon_button::IconButton;
    use crate::components::list_row::{ListRow, RowState};

    /// A square of a hundred pixels in the corner of a window, and what it has looked like.
    struct Square {
        seen: Rc<RefCell<Vec<bool>>>,
        /// Something else lies over it.
        is_covered: Rc<Cell<bool>>,
    }

    impl Render for Square {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let id = ElementId::from("square");
            let hover = Hover::of(&id, window, cx);
            self.seen.borrow_mut().push(hover.is_on(cx));
            let square = div().id(id).size(px(100.));
            // Something has to press it: only what can be pressed knows of a press.
            let square = square.on_click(|_, _, _| {});
            let cover = div().occlude().absolute().inset_0();
            div()
                .size_full()
                .child(hover.track(square))
                .children(self.is_covered.get().then_some(cover))
        }
    }

    /// Counts the presses of two buttons and of the end of a row.
    struct Buttons(Rc<Cell<[usize; 3]>>);

    impl Render for Buttons {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let press = |ix: usize| {
                let pressed = Rc::clone(&self.0);
                move |_: &mut Window, _: &mut App| {
                    let mut all = pressed.get();
                    all[ix] += 1;
                    pressed.set(all);
                }
            };
            let state = RowState::default();
            let row = ListRow::new("row", "Row", div(), state, |_, _, _| {}, |_, _, _| {});
            div()
                .child(Action::new("action", "Delete", ActionLook::Quiet, press(0)))
                .child(IconButton::new("icon", Icon::Bin, "Delete", press(1)))
                .child(row.end(Icon::Play, "Open", press(2)))
        }
    }

    #[gpui_kit::test]
    fn a_double_click_is_one_press(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(crate::ThemeMode::Light, cx))
            .unwrap();
        let pressed = Rc::<Cell<[usize; 3]>>::default();
        let (_, cx) = cx.add_window_view(|_, _| Buttons(Rc::clone(&pressed)));
        cx.run_until_parked();
        for button in ["action", "icon", "row-end"] {
            let position = cx.debug_bounds(button).unwrap().center();
            for click_count in [1, 2] {
                cx.simulate_event(MouseDownEvent {
                    position,
                    click_count,
                    ..MouseDownEvent::default()
                });
                cx.simulate_event(MouseUpEvent {
                    position,
                    click_count,
                    ..MouseUpEvent::default()
                });
            }
        }
        assert_eq!(pressed.get(), [1, 1, 1]);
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
        let is_covered = Rc::new(Cell::new(false));
        let square = Square {
            seen: Rc::clone(&seen),
            is_covered: Rc::clone(&is_covered),
        };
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

        // Something opens over it because of the press, and it is not what the pointer is over.
        let frame = |cx: &mut VisualTestContext| {
            cx.update(Window::simulate_next_frame);
            cx.run_until_parked();
        };
        (0..3).for_each(|_| frame(cx));
        cx.simulate_mouse_down(at(52.), MouseButton::Left, Modifiers::default());
        move_to(53., true, cx);
        is_covered.set(true);
        cx.simulate_mouse_up(at(53.), MouseButton::Left, Modifiers::default());
        (0..3).for_each(|_| frame(cx));
        assert_eq!(last(), Some(false), "the light has stuck");
        is_covered.set(false);
        cx.update(|window, _| window.refresh());
        move_to(52., false, cx);
        assert_eq!(last(), Some(true));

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
