//! What a page opens over itself: a window in the middle of the screen, the same on all of
//! them.

use std::rc::Rc;

use gpui_kit::component::WindowExt;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Pixels, SharedString,
    Stateful, Subscription, Window, div, linear_color_stop, linear_gradient, px,
};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::TextField;
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::middle::Middle;
pub use hp_ui::components::words;
use hp_ui::components::{Callback, spoken};
use hp_ui::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

use super::{i18n, window};

/// Something a window has asked for was refused, and why. The window tells it itself.
#[derive(Clone)]
pub struct Refused(pub SharedString);

/// A page that opens windows over its list.
pub trait OpensCards: Sized + 'static {
    type Card;

    /// The open window, and the list the keyboard goes back to.
    fn opened(&mut self) -> (&mut Option<Self::Card>, &FocusHandle);

    fn close_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (opened, list) = self.opened();
        *opened = None;
        window.focus(list, cx);
        cx.notify();
    }

    /// Tells what this window is refused while it is closed: nobody would see it there.
    fn hears_refusals<W: EventEmitter<Refused>>(
        window: &Entity<W>,
        is_it: fn(&Self::Card) -> bool,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe(window, move |this, _, Refused(problem), cx| {
            if this.opened().0.as_ref().is_none_or(|open| !is_it(open)) {
                let problem = problem.clone();
                cx.defer(move |cx| window::tell_error(&problem, cx));
            }
        })
    }

    /// What the cross of an open window does.
    fn closer(cx: &Context<Self>) -> Callback {
        let this = cx.weak_entity();
        Rc::new(move |window, cx| {
            let _ = this.update(cx, |this, cx| this.close_card(window, cx));
        })
    }
}

/// `name` is what a screen reader calls the window. `close` is what Escape and a press beside
/// it do.
pub fn card(
    id: impl Into<SharedString>,
    name: SharedString,
    content: AnyElement,
    close: Callback,
) -> Middle {
    Middle::new(id, name, move |window, cx| close(window, cx)).child(content)
}

/// The heading of a window and the cross that closes it.
pub fn head(title: impl IntoElement, close: Callback, cx: &App) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(14.))
        .px(metrics::WINDOW_SPACE)
        .pt(metrics::WINDOW_SPACE)
        .pb(metrics::TITLE_SPACE - metrics::GLOW)
        .child(div().flex_1().min_w_0().child(title))
        .child(close_button(close, cx))
}

/// A heading of words alone.
pub fn title(text: impl Into<SharedString>) -> Div {
    div().text_role(TextRole::Panel).child(spoken(text))
}

/// A heading that tells what the window is about: its picture, its name and a line below.
pub fn subject(
    picture: impl IntoElement,
    name: impl Into<SharedString>,
    about: SharedString,
    cx: &App,
) -> Div {
    let name = title(name).line_clamp(2);
    beside(picture, name, subtitle(about, cx))
}

/// The same with a name that can be changed in its place.
pub fn subject_field(
    picture: impl IntoElement,
    name: TextField,
    about: SharedString,
    cx: &App,
) -> Div {
    // The line stands below the words in the field, not below its edge.
    let about = subtitle(about, cx).px(metrics::FIELD_SPACE);
    beside(picture, div().flex().child(name.heading()), about)
}

fn beside(picture: impl IntoElement, name: Div, about: Div) -> Div {
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(4.))
        .child(name)
        .child(about);
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .child(picture)
        .child(words)
}

/// The quiet line below a name.
pub fn subtitle(text: SharedString, cx: &App) -> Div {
    div()
        .truncate()
        .text_role(TextRole::Small)
        .text_color(tokens(cx).text.tertiary)
        .child(spoken(text))
}

fn close_button(close: Callback, cx: &App) -> impl IntoElement {
    let name = i18n::text("window.close", cx);
    let press = move |window: &mut Window, cx: &mut App| close(window, cx);
    IconButton::new("card-close", Icon::Close, name, press)
        .small()
        .last()
}

/// A row of a window that offers something: its picture, its name and a line below. What to press
/// comes after them.
pub fn offer(
    picture: impl IntoElement,
    name: impl Into<SharedString>,
    about: Div,
    cx: &App,
) -> Stateful<Div> {
    let id = name.into();
    let name = spoken(id.clone());
    let name = div().truncate().text_role(TextRole::BodyStrong).child(name);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(14.))
        .h(metrics::ROW)
        .px(metrics::FIELD_SPACE)
        .rounded(metrics::RADIUS_ROW)
        .bg(tokens(cx).bg.field)
        .child(picture)
        .child(div().flex_1().min_w_0().child(name).child(about))
}

/// The part of a window between its heading and its buttons. It scrolls when the screen is too
/// low for all of it.
pub fn body(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(metrics::PART_SPACE)
        .px(metrics::WINDOW_SPACE)
        // What scrolls is cut at its edges, and the glow round a field lies beyond them.
        .pt(metrics::GLOW)
        .pb(EDGE)
        .overflow_y_scroll()
}

/// The room between the parts of a window and its buttons. It scrolls with the parts.
const EDGE: Pixels = px(22. - 3.);

/// Lies over the end of what scrolls, so that it fades instead of being cut. When there is
/// nothing more to scroll to, only empty room is under it.
fn edge(cx: &App) -> Div {
    let island = tokens(cx).bg.island;
    let clear = linear_color_stop(island.opacity(0.), 0.);
    // Not beyond what scrolls: the corners of the window are round.
    let side = metrics::WINDOW_SPACE - metrics::GLOW;
    div()
        .absolute()
        .left(side)
        .right(side)
        .top(-EDGE)
        .h(EDGE)
        .bg(linear_gradient(180., clear, linear_color_stop(island, 1.)))
}

/// The buttons of a window: the main one last, taking the room that is left.
pub fn foot(cx: &App) -> Div {
    div()
        .relative()
        .flex()
        .flex_none()
        .gap(metrics::GAP)
        .px(metrics::WINDOW_SPACE)
        .pt(metrics::FOOT_SPACE - EDGE)
        .pb(metrics::WINDOW_SPACE)
        .child(edge(cx))
}

/// The end of a window without buttons.
pub fn end(cx: &App) -> Div {
    div()
        .relative()
        .flex_none()
        .h(metrics::WINDOW_SPACE - EDGE)
        .child(edge(cx))
}

/// What is wrong, among the words of a window.
pub fn trouble(text: impl Into<SharedString>, cx: &App) -> Div {
    words(text, cx).text_color(tokens(cx).signal.fg)
}

/// The button that closes a question and changes nothing.
pub fn cancel(id: &'static str, cx: &App) -> Action {
    let label = i18n::text("confirm.cancel", cx);
    Action::new(id, label, ActionLook::Quiet, WindowExt::close_dialog)
}

/// Something wrong with what the window is about, before anything else in it.
pub fn alert(text: impl Into<SharedString>, cx: &App) -> Div {
    let signal = tokens(cx).signal;
    note(text, cx).bg(signal.bg).text_color(signal.fg)
}

/// Something short to know before a choice is made.
pub fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    let words = div().flex_1().min_w_0().child(spoken(text));
    ground(cx)
        .flex()
        .items_center()
        .gap(px(12.))
        .child(Glyph::new(Icon::Info, metrics::ICON))
        .child(words)
}

/// Something to know about it.
pub fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    ground(cx).child(spoken(text))
}

/// Where a few sentences lie apart from the rest of a window.
fn ground(cx: &App) -> Div {
    div()
        .text_role(TextRole::Body)
        .text_color(tokens(cx).text.secondary)
        .flex_none()
        .px(metrics::FIELD_SPACE)
        .py(metrics::FIELD_TOP)
        .rounded(metrics::RADIUS)
        .bg(tokens(cx).bg.field)
}
