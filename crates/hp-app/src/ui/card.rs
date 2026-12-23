//! What a page opens over itself: a window in the middle of the screen, the same on all of
//! them.

use gpui_kit::component::WindowExt;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, SharedString, Window, div, px};
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::middle::Middle;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::i18n;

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
        .pt(px(22.))
        .pb(px(16.))
        .child(div().flex_1().min_w_0().child(title))
        .child(close_button(close, cx))
}

/// A heading of words alone.
pub fn title(text: impl Into<SharedString>) -> Div {
    div().text_role(TextRole::Panel).child(text.into())
}

fn close_button(close: Callback, cx: &App) -> impl IntoElement {
    let name = i18n::text("window.close", cx);
    let press = move |window: &mut Window, cx: &mut App| close(window, cx);
    IconButton::new("card-close", Icon::Close, name, press)
        .small()
        .last()
}

/// The part of a window between its heading and its buttons. It scrolls when the screen is too
/// low for all of it.
pub fn body(id: &'static str) -> gpui_kit::Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(8.))
        .px(metrics::WINDOW_SPACE)
        // The glow round a field needs some room.
        .py(px(4.))
        .overflow_y_scroll()
}

/// The buttons of a window: the main one last, taking the room that is left.
pub fn foot() -> Div {
    div()
        .flex()
        .flex_none()
        .gap(metrics::GAP)
        .px(metrics::WINDOW_SPACE)
        .pt(px(18.))
        .pb(px(24.))
}

/// A few sentences in a window or in a question.
pub fn words(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_role(TextRole::Body)
        .text_color(tokens(cx).text.secondary)
        .child(text.into())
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

/// Something to know about it.
pub fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    words(text, cx)
        .flex_none()
        .px(px(16.))
        .py(px(12.))
        .rounded(metrics::RADIUS)
        .bg(tokens(cx).bg.field)
}
