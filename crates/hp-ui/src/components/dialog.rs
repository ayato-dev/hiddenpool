//! Questions and small tasks in the middle of the screen. gpui-kit keeps the focus inside,
//! closes on `Esc` and returns the focus to where it was.

use gpui_kit::component::dialog::{Dialog, DialogEntrance};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement as _, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::action::Action;
use crate::{TextRole, TextStyled as _, metrics, tokens};

/// What gpui-kit leaves below a heading by itself.
const KIT_SPACE: Pixels = px(8.);

/// The frame of a dialog: use it inside `window.open_dialog`.
#[must_use]
pub fn framed(dialog: Dialog, width: Pixels, cx: &App) -> Dialog {
    let t = tokens(cx);
    dialog
        .close_button(false)
        // `Enter` belongs to the field or the button that has the focus. By itself the dialog
        // would take it for a yes and close, whatever is written in it, and nobody else would
        // hear of it.
        .on_ok(|_, _, cx| {
            cx.propagate();
            false
        })
        .entrance(DialogEntrance::FadeSlide)
        .w(width)
        .p(metrics::WINDOW_SPACE)
        // Even one that nobody sees would take a pixel from each side.
        .border_0()
        .bg(t.bg.island)
}

/// [`framed`] with a heading.
#[must_use]
pub fn titled(dialog: Dialog, title: impl Into<SharedString>, width: Pixels, cx: &App) -> Dialog {
    framed(dialog, width, cx).centered().title(
        div()
            .pb(metrics::TITLE_SPACE - KIT_SPACE)
            .text_role(TextRole::Panel)
            .text_color(tokens(cx).text.primary)
            .child(title.into()),
    )
}

/// What stands in a dialog below its heading: the parts, which are its children, and the
/// buttons. Each of them begins and ends where the heading does, and so does the ground of
/// whatever can be pressed.
#[derive(Default, IntoElement)]
pub struct Contents {
    parts: Vec<AnyElement>,
    buttons: Vec<AnyElement>,
}

impl Contents {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// They share the width equally. The main one is the last.
    #[must_use]
    pub fn buttons(mut self, buttons: impl IntoIterator<Item = Action>) -> Self {
        let buttons = buttons.into_iter().map(Action::wide);
        self.buttons
            .extend(buttons.map(IntoElement::into_any_element));
        self
    }
}

impl ParentElement for Contents {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.parts.extend(elements);
    }
}

/// What scrolls is cut at its edges, and the glow round a field and the ground of a line in a
/// list of the kit lie beyond them.
const BEYOND: Pixels = px(4.);

impl RenderOnce for Contents {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let column = || div().flex().flex_col();
        // The buttons stay in sight however many parts there are.
        let parts = column()
            .id("parts")
            .max_h(metrics::WINDOW_PARTS.min(room(window)) + BEYOND * 2.)
            .p(BEYOND)
            .m(-BEYOND)
            .overflow_y_scroll()
            .gap(metrics::PART_SPACE)
            .children(self.parts);
        column()
            .gap(metrics::FOOT_SPACE)
            .child(parts)
            .when(!self.buttons.is_empty(), |this| {
                this.child(div().flex().gap(metrics::GAP).children(self.buttons))
            })
    }
}

/// How high the parts of a dialog may be, so that the dialog itself fits into the window. The kit
/// scrolls one that does not fit; on a Mac it would then take the wheel from the list in it and
/// pull the whole dialog past its ends.
#[must_use]
pub fn room(window: &Window) -> Pixels {
    window.viewport_size().height - metrics::DIALOG_REST
}

/// Lines one below the other.
#[must_use]
pub fn lines() -> Div {
    div().flex().flex_col().gap(metrics::LINE_SPACE)
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use gpui_kit::{Bounds, Context, Render, TestAppContext, size};

    use super::*;
    use crate::components::action::ActionLook;
    use crate::components::check::CheckRow;

    const WIDTH: Pixels = px(548.);

    /// With so many parts between the heading and the buttons.
    struct Shown(usize);

    impl Render for Shown {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let button =
                |id: &'static str| Action::new(id, "Да, конечно", ActionLook::Quiet, |_, _| {});
            let more = (2..self.0).map(|_| div().flex_none().h(metrics::CONTROL));
            let contents = Contents::new()
                .child(CheckRow::new(
                    "tick",
                    "Больше не спрашивать",
                    false,
                    |_, _, _| {},
                ))
                .child(div().flex().child(button("whole").wide()))
                .children(more)
                .buttons([button("no"), button("yes")]);
            div().size_full().child(div().w(WIDTH).child(contents))
        }
    }

    #[gpui_kit::test]
    fn everything_in_a_window_stands_on_the_same_edges(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(crate::ThemeMode::Light, cx))
            .unwrap();
        let (_, cx) = cx.add_window_view(|_, _| Shown(2));
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.run_until_parked();
        let mut bounds = |id: &'static str| -> Bounds<Pixels> { cx.debug_bounds(id).unwrap() };
        let [tick, whole, no, yes] = ["tick", "whole", "no", "yes"].map(&mut bounds);
        for (left, right) in [(tick, tick), (whole, whole), (no, yes)] {
            assert_eq!((left.left(), right.right()), (px(0.), WIDTH));
        }
        assert_eq!(no.size, yes.size);
        assert_eq!(yes.left() - no.right(), metrics::GAP);
        // A row to tick is as high as a button, and nothing touches what stands above it.
        assert_eq!(
            (tick.size.height, no.size.height),
            (metrics::CONTROL, metrics::CONTROL)
        );
        assert_eq!(whole.top() - tick.bottom(), metrics::PART_SPACE);
        assert_eq!(no.top() - whole.bottom(), metrics::FOOT_SPACE);
    }
    #[gpui_kit::test]
    fn the_buttons_stay_in_sight_however_much_there_is(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(crate::ThemeMode::Light, cx))
            .unwrap();
        let (_, cx) = cx.add_window_view(|_, _| Shown(30));
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.run_until_parked();
        let yes = cx.debug_bounds("yes").unwrap();
        assert_eq!(yes.size.height, metrics::CONTROL);
        // The rest is for the heading and the space round it.
        assert!(yes.bottom() <= px(600. - 100.), "{yes:?}");
    }
}
