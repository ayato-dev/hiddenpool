//! Places to go, cell by cell: the sections of the program in the top bar and the sections of
//! the settings in a column (07 §2.2, §8.1). `Tab` stops once, at the current cell; arrows
//! walk the cells; `Enter`, `Space` or a click opens one.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{Transition, transition};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::feedback::{Hover, focus_frame, focus_of};
use crate::{Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

/// How the strip above the current section and the line under the pointer grow.
const GROW: Duration = Duration::from_millis(140);
const CURRENT_STRIP: f32 = 4.;
const HOVER_LINE: f32 = 2.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListLook {
    /// A row in the top bar: the current cell joins the page under a yellow strip.
    Bar,
    /// A column on a page: the current cell is solid.
    Column,
}

#[derive(Debug, Clone)]
pub struct ListItem {
    pub label: SharedString,
    /// Shown instead of the label, which then moves to the tooltip.
    pub icon: Option<Icon>,
    /// The shortcut for the tooltip, such as `Ctrl+2`.
    pub keys: Option<SharedString>,
}

type OnOpen = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct CellList {
    id: SharedString,
    name: SharedString,
    look: ListLook,
    items: Vec<ListItem>,
    current: Option<usize>,
    focus: FocusHandle,
    on_open: OnOpen,
}

impl CellList {
    /// `name` is what a screen reader calls the list. `focus` belongs to the current cell, so
    /// whoever holds it can bring the keyboard here.
    pub fn new(
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        look: ListLook,
        focus: &FocusHandle,
        on_open: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            look,
            items: Vec::new(),
            current: None,
            focus: focus.clone(),
            on_open: Rc::new(on_open),
        }
    }

    #[must_use]
    pub fn items(mut self, items: impl IntoIterator<Item = ListItem>) -> Self {
        self.items = items.into_iter().collect();
        self
    }

    /// The cell that is open; `None` when the open place is not in this list.
    #[must_use]
    pub fn current(mut self, current: Option<usize>) -> Self {
        self.current = current;
        self
    }

    /// One handle per cell; the current one uses the handle of the owner.
    fn handles(&self, window: &mut Window, cx: &mut App) -> Vec<FocusHandle> {
        let stop = self.current.unwrap_or(0);
        (0..self.items.len())
            .map(|ix| {
                let handle = if ix == stop {
                    self.focus.clone()
                } else {
                    focus_of(&self.cell_id(ix), window, cx)
                };
                handle.tab_stop(ix == stop)
            })
            .collect()
    }

    fn cell_id(&self, ix: usize) -> ElementId {
        ElementId::NamedInteger(self.id.clone(), ix as u64)
    }
}

/// Where a key takes the focus from cell `from` of `count`.
fn target(look: ListLook, key: &str, from: usize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let (back, forth) = match look {
        ListLook::Bar => ("left", "right"),
        ListLook::Column => ("up", "down"),
    };
    match key {
        "home" => Some(0),
        "end" => Some(last),
        key if key == back => Some(from.saturating_sub(1)),
        key if key == forth => Some((from + 1).min(last)),
        _ => None,
    }
}

impl RenderOnce for CellList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handles = self.handles(window, cx);
        let cells: Vec<AnyElement> = self
            .items
            .iter()
            .zip(&handles)
            .enumerate()
            .map(|(ix, (item, focus))| self.cell(ix, item, focus, window, cx))
            .collect();
        let look = self.look;
        let on_key = move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            let Some(from) = handles.iter().position(|handle| handle.is_focused(window)) else {
                return;
            };
            if let Some(to) = target(look, &event.keystroke.key, from, handles.len()) {
                window.focus(&handles[to], cx);
                cx.stop_propagation();
            }
        };
        div()
            .id(self.id)
            .role(Role::Navigation)
            .aria_label(self.name)
            .on_key_down(on_key)
            .flex()
            .map(|this| match look {
                ListLook::Bar => this.h_full(),
                ListLook::Column => this.flex_col(),
            })
            .children(cells)
    }
}

impl CellList {
    fn cell(
        &self,
        ix: usize,
        item: &ListItem,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let t = tokens(cx);
        let id = self.cell_id(ix);
        let current = self.current == Some(ix);
        let hover = Hover::of(&id, window, cx);
        let pointed = hover.is_on(cx) && !current;
        let mut grow = |channel: &'static str, target: f32| {
            let policy = Transition::new(GROW);
            transition((id.clone(), channel), target, policy, window, cx)
        };
        let strip = grow("strip", if current { CURRENT_STRIP } else { 0. });
        let line = grow("line", if pointed { HOVER_LINE } else { 0. });
        let frame = focus_frame(focus, window, cx);
        let on_open = Rc::clone(&self.on_open);
        let hint = tooltip_text(item);

        let cell = div()
            .id(id)
            .track_focus(focus)
            .role(Role::Button)
            .aria_label(item.label.clone())
            .aria_selected(current)
            .on_click(move |_, window, cx| on_open(ix, window, cx))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .text_role(if current {
                TextRole::BodyStrong
            } else {
                TextRole::Body
            })
            .text_color(if current || pointed {
                t.text.primary
            } else {
                t.text.secondary
            })
            .border_color(t.line.cell)
            .map(|this| match self.look {
                ListLook::Bar => this
                    .h_full()
                    .px(metrics::CELL_SMALL)
                    .border_r_1()
                    .when(current, |this| this.bg(t.bg.page))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(strip))
                            .bg(t.accent.fill),
                    ),
                ListLook::Column => this
                    .h(metrics::SECTION_BAR)
                    .px(metrics::CELL)
                    .border_b_1()
                    .when(current, |this| {
                        this.bg(t.bg.inverse).text_color(t.text.on_inverse)
                    }),
            })
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(line))
                    .bg(t.text.primary),
            )
            .map(|this| match item.icon {
                Some(icon) => this.child(PixelIcon::new(icon, metrics::ICON)),
                None => this.child(item.label.clone()),
            })
            .when_some(hint, |this, hint| {
                this.tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
            })
            .children(frame);
        hover.track(cell).into_any_element()
    }
}

/// What the cell itself does not say.
fn tooltip_text(item: &ListItem) -> Option<SharedString> {
    match (&item.icon, &item.keys) {
        (Some(_), Some(keys)) => Some(format!("{}  {keys}", item.label).into()),
        (Some(_), None) => Some(item.label.clone()),
        (None, keys) => keys.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_follow_the_direction_of_the_list_and_stop_at_its_ends() {
        let bar = |key, from| target(ListLook::Bar, key, from, 3);
        assert_eq!((bar("right", 0), bar("right", 2)), (Some(1), Some(2)));
        assert_eq!((bar("left", 2), bar("left", 0)), (Some(1), Some(0)));
        assert_eq!((bar("home", 2), bar("end", 0)), (Some(0), Some(2)));
        assert_eq!(bar("down", 0), None);
        assert_eq!(target(ListLook::Column, "down", 0, 3), Some(1));
        assert_eq!(target(ListLook::Column, "right", 0, 3), None);
        assert_eq!(target(ListLook::Column, "down", 0, 0), None);
    }
}
