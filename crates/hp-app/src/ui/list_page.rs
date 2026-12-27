//! What the pages with rows have in common: their island and the bar about the chosen ones.

use std::collections::HashSet;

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

/// An island no higher than its rows. It scrolls as a whole when there is no room for it.
pub fn low_island(
    id: &'static str,
    rows: impl IntoIterator<Item = impl IntoElement>,
    cx: &App,
) -> impl IntoElement {
    let island = div()
        .p(metrics::ISLAND_SPACE)
        .rounded(metrics::RADIUS_ISLAND)
        .bg(tokens(cx).bg.island)
        .children(rows);
    div()
        .id(id)
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(island)
}

/// The width of a column: as wide as the widest value in it, so that the room between the columns
/// is the same for the eye as well. The values of a list repeat; each is measured once.
pub fn widest(
    role: TextRole,
    values: impl IntoIterator<Item = SharedString>,
    window: &Window,
) -> Pixels {
    let values: HashSet<_> = values.into_iter().collect();
    let widths = values.into_iter().map(|value| role.width(value, window));
    widths.fold(px(0.), Pixels::max)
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
