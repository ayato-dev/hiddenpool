//! What the pages with a list have in common: the island of the rows and the bar about the
//! chosen ones.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Pixels, SharedString, Window, div, px};
use hp_ui::components::icon_button::IconButton;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, motion, tokens};

use super::i18n;

/// The island the rows lie on.
pub fn island(cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .p(metrics::ISLAND_SPACE)
        .rounded(metrics::RADIUS_ISLAND)
        .bg(tokens(cx).bg.island)
}

/// A value of a row, as wide as the values of the same kind in the other rows.
pub fn value(text: SharedString, width: Pixels, cx: &App) -> Div {
    div()
        .flex_none()
        .w(width)
        .pr(px(16.))
        .text_role(TextRole::Body)
        .text_color(tokens(cx).text.secondary)
        .child(div().truncate().child(text))
}

/// How many rows are chosen, what can be done with them, and the way to choose none.
pub fn chosen_bar(
    count: usize,
    buttons: impl IntoIterator<Item = AnyElement>,
    clear: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let none = i18n::text("profiles.choose_none", cx);
    let none = IconButton::new("choose-none", Icon::Close, none, clear);
    let bar = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(metrics::ISLAND_SPACE)
        .p(metrics::ISLAND_SPACE)
        .rounded(metrics::RADIUS_ISLAND)
        .bg(tokens(cx).bg.island)
        .child(
            div()
                .flex_1()
                .pl(metrics::FIELD_SPACE)
                .text_role(TextRole::Heading)
                .child(i18n::text_counted("profiles.chosen", count, cx)),
        )
        .children(buttons)
        .child(none);
    motion::arrive(bar, "chosen-bar", window, cx).into_any_element()
}
