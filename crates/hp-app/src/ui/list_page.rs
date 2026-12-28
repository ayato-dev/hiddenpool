//! What the pages with rows have in common: their island, the way rows are chosen and the bar
//! about the chosen ones.

use std::collections::HashSet;
use std::hash::Hash;

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, FocusHandle, KeyDownEvent, Pixels, ScrollStrategy,
    SharedString, UniformListScrollHandle, Window, div, px,
};
use hp_ui::components::empty_state::EmptyState;
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::list_row::RowState;
use hp_ui::components::spoken;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, motion, tokens};

use super::selection::{Selection, Step};
use super::{format, i18n};
use crate::locale::Locale;

/// A page whose rows are chosen with the mouse and with the keyboard (07 §3.6).
pub trait ChoosesRows: Sized + 'static {
    /// The id of a row.
    type Row: Copy + Eq + Hash;

    /// All of them in their order.
    fn rows(&self) -> Vec<Self::Row>;
    fn selection(&self) -> &Selection<Self::Row>;
    fn selection_mut(&mut self) -> &mut Selection<Self::Row>;
    /// What has the keyboard while the person goes through the rows, and what scrolls them.
    fn list(&self) -> (&FocusHandle, &UniformListScrollHandle);
    /// What a press on a row and `Enter` do.
    fn open_row(&mut self, row: Self::Row, window: &mut Window, cx: &mut Context<Self>);

    /// The chosen rows, or the one under the cursor.
    fn targets(&self) -> Vec<Self::Row> {
        self.selection().targets(&self.rows())
    }

    fn choose_all(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows();
        self.selection_mut().choose_all(&rows);
        cx.notify();
    }

    fn choose_none(&mut self, cx: &mut Context<Self>) {
        self.selection_mut().clear();
        cx.notify();
    }

    fn on_row_click(
        &mut self,
        row: Self::Row,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(self.list().0, cx);
        let modifiers = event.modifiers();
        if modifiers.shift {
            self.choose_up_to(row);
        } else if modifiers.secondary(cx) {
            self.selection_mut().toggle(row);
        } else {
            self.open_row(row, window, cx);
        }
        cx.notify();
    }

    /// A press on the mark of a row.
    fn on_row_check(&mut self, row: Self::Row, event: &ClickEvent, cx: &mut Context<Self>) {
        if event.modifiers().shift {
            self.choose_up_to(row);
        } else {
            self.selection_mut().toggle(row);
        }
        cx.notify();
    }

    fn choose_up_to(&mut self, row: Self::Row) {
        let rows = self.rows();
        self.selection_mut().extend_to(row, &rows);
    }

    fn on_list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, cursor) = (event.keystroke.key.as_str(), self.selection().cursor());
        // Every other key belongs to the button of the bar that has the keyboard.
        if key != "escape" && !self.list().0.is_focused(window) {
            return;
        }
        match (key, cursor) {
            ("escape", _) => {
                self.selection_mut().clear();
                // The bar goes, and the keyboard may be on one of its buttons.
                window.focus(self.list().0, cx);
            }
            ("space", Some(row)) => self.selection_mut().toggle(row),
            ("enter", Some(row)) => self.open_row(row, window, cx),
            _ => {
                let Some(step) = Step::of(key) else { return };
                let (extend, rows) = (event.keystroke.modifiers.shift, self.rows());
                if let Some(ix) = self.selection_mut().step(step, extend, &rows) {
                    let (_, scroll) = self.list();
                    scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
                }
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// How a row looks. `open` is the one whose window is open.
    fn state_of(&self, row: Self::Row, open: Option<Self::Row>, window: &Window) -> RowState {
        let is_under_cursor = self.selection().cursor() == Some(row);
        RowState {
            checked: self.selection().contains(row),
            choosing: !self.selection().is_empty(),
            open: open == Some(row),
            under_cursor: is_under_cursor && has_keyboard(self.list().0, window),
        }
    }
}

/// The row the keyboard is at where rows are not chosen but only opened, and what scrolls them.
#[derive(Default)]
pub struct Cursor {
    pub row: usize,
    pub scroll: UniformListScrollHandle,
}

impl Cursor {
    /// Goes where the key leads in a list of so many rows. Answers whether it leads anywhere.
    pub fn follow(&mut self, key: &str, count: usize) -> bool {
        let to = Step::of(key).and_then(|step| step.from(Some(self.row), count));
        if let Some(row) = to {
            self.row = row;
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        to.is_some()
    }

    /// Not below the last row, whatever has gone from the list.
    pub fn stay_within(&mut self, count: usize) {
        self.row = self.row.min(count.saturating_sub(1));
    }
}

/// Whether the person goes through the rows of the list with the keyboard.
pub fn has_keyboard(list: &FocusHandle, window: &Window) -> bool {
    list.is_focused(window) && window.last_input_was_keyboard()
}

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

/// Instead of the rows when a search has found none of them.
pub fn nothing_found(show_all: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> AnyElement {
    let label = i18n::text("profiles.show_all", cx);
    EmptyState::new(i18n::text("profiles.not_found", cx), "")
        .action(Icon::Undo, label, show_all)
        .into_any_element()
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

/// The widths of the columns of a list, for as long as they hold: a frame has no time for every
/// row there is. The words of a row change with the language, and those about a moment with the day.
#[derive(Default)]
pub struct Widths<W> {
    widths: W,
    /// `None`: the rows are not what they were.
    of: Option<(Locale, i64)>,
}

impl<W: Copy> Widths<W> {
    /// Call when the rows have changed.
    pub fn forget(&mut self) {
        self.of = None;
    }

    pub fn get(&mut self, cx: &App, measure: impl FnOnce() -> W) -> W {
        let now = Some((i18n::locale(cx), format::today()));
        if self.of != now {
            self.widths = measure();
            self.of = now;
        }
        self.widths
    }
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
                .child(spoken(i18n::text_counted("profiles.chosen", count, cx))),
        )
        .children(buttons)
        .child(none);
    motion::arrive(bar, "chosen-bar", window, cx).into_any_element()
}
