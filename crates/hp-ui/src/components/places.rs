//! Places to go: the sections of the program in the menu on the left, and tabs on a page
//! (07 §2.2). `Tab` stops once, at the current place; arrows walk them; `Enter`, `Space` or a
//! click opens one.

use std::rc::Rc;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, FocusHandle, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, RenderOnce, Role, ScrollHandle, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::feedback::{Hover, focus_of, focus_ring};
use super::slide::Slide;
use super::tile::Tile;
use crate::motion::{shade, travel};
use crate::{Icon, TextRole, TextStyled as _, Tone, metrics, tokens};

/// Between the lines of the menu.
const MENU_GAP: f32 = 4.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacesLook {
    /// A column with a tile before each name; a mark slides to the current one.
    Menu,
    /// A row of tabs on the ground between the islands; a mark slides here as well.
    Tabs,
}

#[derive(Debug, Clone, Default)]
pub struct Place {
    pub label: SharedString,
    /// The sign of a line of the menu.
    pub sign: Option<(Icon, Tone)>,
    /// The shortcut for the tooltip, such as `Ctrl+2`.
    pub keys: Option<SharedString>,
    /// How many things are inside.
    pub count: Option<SharedString>,
    /// A dot of this colour before the label.
    pub color: Option<Hsla>,
}

type OnOpen = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Places {
    id: SharedString,
    name: SharedString,
    look: PlacesLook,
    items: Vec<Place>,
    current: Option<usize>,
    focus: FocusHandle,
    scroll: Option<ScrollHandle>,
    on_open: OnOpen,
}

/// What stands in a line of the menu: the sign in the middle of a place as wide as a tile,
/// whatever its own size is, so that the words after it stand one below the other.
pub fn menu_line(sign: impl IntoElement) -> Div {
    let sign = div()
        .flex()
        .flex_none()
        .w(metrics::TILE_SMALL)
        .justify_center()
        .child(sign);
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .px(metrics::ISLAND_SPACE)
        .child(sign)
}

impl Places {
    /// `name` is what a screen reader calls the list. `focus` belongs to the current place, so
    /// whoever holds it can bring the keyboard here.
    pub fn new(
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        look: PlacesLook,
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
            scroll: None,
            on_open: Rc::new(on_open),
        }
    }

    #[must_use]
    pub fn items(mut self, items: impl IntoIterator<Item = Place>) -> Self {
        self.items = items.into_iter().collect();
        self
    }

    /// The place that is open; `None` when it is not in this list.
    #[must_use]
    pub fn current(mut self, current: Option<usize>) -> Self {
        self.current = current;
        self
    }

    /// Lets the row shrink below the width of its tabs and scroll.
    #[must_use]
    pub fn scroll(mut self, handle: &ScrollHandle) -> Self {
        self.scroll = Some(handle.clone());
        self
    }

    /// One handle per place; the current one uses the handle of the owner.
    fn handles(&self, window: &mut Window, cx: &mut App) -> Vec<FocusHandle> {
        let stop = self.current.unwrap_or(0);
        (0..self.items.len())
            .map(|ix| {
                let handle = if ix == stop {
                    self.focus.clone()
                } else {
                    focus_of(&self.place_id(ix), window, cx)
                };
                handle.tab_stop(ix == stop)
            })
            .collect()
    }

    fn place_id(&self, ix: usize) -> ElementId {
        ElementId::NamedInteger(self.id.clone(), ix as u64)
    }

    /// The ground that slides under the current line of the menu.
    fn mark(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let ix = self.current.filter(|_| self.look == PlacesLook::Menu)?;
        #[allow(clippy::cast_precision_loss, reason = "a menu has a few lines")]
        let target = ix as f32 * (metrics::MENU_ROW / px(1.) + MENU_GAP);
        let top = travel(&self.id.clone().into(), "mark", target, window, cx);
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(top))
                .h(metrics::MENU_ROW)
                .rounded(metrics::RADIUS_ROW)
                .bg(tokens(cx).bg.field)
                .into_any_element(),
        )
    }
}

/// Where a key takes the focus from place `from` of `count`.
fn target(look: PlacesLook, key: &str, from: usize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let (back, forth) = match look {
        PlacesLook::Tabs => ("left", "right"),
        PlacesLook::Menu => ("up", "down"),
    };
    match key {
        "home" => Some(0),
        "end" => Some(last),
        key if key == back => Some(from.saturating_sub(1)),
        key if key == forth => Some((from + 1).min(last)),
        _ => None,
    }
}

impl RenderOnce for Places {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let handles = self.handles(window, cx);
        let look = self.look;
        let slide = Slide::of(&ElementId::from(self.id.clone()), window, cx);
        let mark = if look == PlacesLook::Menu {
            self.mark(window, cx)
        } else {
            let mark = slide.mark(self.current, px(0.), window, cx);
            mark.map(|mark| {
                mark.rounded(metrics::RADIUS_SMALL)
                    .bg(t.bg.hover)
                    .into_any_element()
            })
        };
        let is_marked = mark.is_some();
        let places: Vec<AnyElement> = self
            .items
            .iter()
            .zip(&handles)
            .enumerate()
            .map(|(ix, (item, focus))| {
                let place = self.place(ix, item, focus, window, cx);
                if look == PlacesLook::Menu {
                    return place.into_any_element();
                }
                // Until the mark knows the way, the tab lies on a ground of its own.
                let place = place.when(!is_marked && self.current == Some(ix), |this| {
                    this.bg(t.bg.hover)
                });
                place.child(slide.spot(ix)).into_any_element()
            })
            .collect();
        let on_key = move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            let Some(from) = handles.iter().position(|handle| handle.is_focused(window)) else {
                return;
            };
            if let Some(to) = target(look, &event.keystroke.key, from, handles.len()) {
                window.focus(&handles[to], cx);
                cx.stop_propagation();
            }
        };
        let list = div()
            .id(self.id)
            .role(Role::Navigation)
            .aria_label(self.name)
            .on_key_down(on_key)
            .flex();
        if look == PlacesLook::Menu {
            return list
                .relative()
                .flex_col()
                .gap(px(MENU_GAP))
                .children(mark)
                .children(places)
                .into_any_element();
        }
        // The tabs scroll inside their track, so its round ends stay in place.
        div()
            .flex()
            .min_w_0()
            .h(metrics::CONTROL)
            .p(metrics::TRACK_SPACE)
            .rounded(metrics::RADIUS)
            .bg(t.bg.island)
            .child(
                list.relative()
                    .gap(px(3.))
                    .when_some(self.scroll, |this, handle| {
                        this.min_w_0().overflow_x_scroll().track_scroll(&handle)
                    })
                    .children(mark)
                    .children(places),
            )
            .into_any_element()
    }
}

impl Places {
    fn place(
        &self,
        ix: usize,
        item: &Place,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let t = tokens(cx);
        let id = self.place_id(ix);
        let current = self.current == Some(ix);
        let hover = Hover::of(&id, window, cx);
        let pointed = hover.is_on(cx);
        let ink = if current || pointed {
            t.text.primary
        } else {
            t.text.tertiary
        };
        let ink = shade(&id, "ink", ink, window, cx);
        // Half of the ground the place would get; the current one lies on it already.
        let whole = match self.look {
            PlacesLook::Menu => t.bg.field,
            PlacesLook::Tabs => t.bg.hover,
        };
        let share = if current { 0. } else { 1. };
        let grounds = [0., 0.5, 0.9].map(|part| whole.opacity(part * share));
        let ground = shade(&id, "ground", hover.choose(grounds, cx), window, cx);
        let on_open = Rc::clone(&self.on_open);
        let (owner, focused) = (self.focus.clone(), focus.clone());
        let has_tabs = self.look == PlacesLook::Tabs;
        let hint = item.keys.clone();
        let place = div()
            .id(id.clone())
            .track_focus(focus)
            .role(Role::Button)
            .aria_label(item.label.clone())
            .aria_selected(current)
            .on_click(move |_, window, cx| {
                // The place that is open has the handle of the owner, and the keyboard goes along.
                if has_tabs && focused.is_focused(window) {
                    window.focus(&owner, cx);
                }
                on_open(ix, window, cx);
            })
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .bg(ground)
            .text_color(ink)
            .when_some(hint, |this, hint| {
                this.tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
            });
        let place = if self.look == PlacesLook::Menu {
            let count = item.count.clone().map(|count| badge(count, cx));
            let tile = item.sign.map(|(icon, tone)| {
                Tile::new(icon, tone)
                    .size(metrics::TILE_SMALL)
                    .full(current)
            });
            let line = menu_line(div().children(tile))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(item.label.clone()),
                )
                .children(count);
            place
                .h(metrics::MENU_ROW)
                .rounded(metrics::RADIUS_ROW)
                .text_role(TextRole::Name)
                .child(line)
                .children(focus_ring(focus, metrics::RADIUS_ROW, window, cx))
        } else {
            place
                .h_full()
                .gap(px(8.))
                .px(px(14.))
                .rounded(metrics::RADIUS_SMALL)
                .text_role(TextRole::Body)
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .children(item.color.map(super::dot))
                .child(item.label.clone())
                .children(item.count.clone().map(|count| {
                    div()
                        .text_role(TextRole::Caption)
                        .text_color(t.text.tertiary)
                        .child(count)
                }))
                .children(focus_ring(focus, metrics::RADIUS_SMALL, window, cx))
        };
        hover.track(place)
    }
}

/// A number that wants to be noticed.
fn badge(count: SharedString, cx: &App) -> impl IntoElement {
    let t = tokens(cx);
    div()
        .flex()
        .flex_none()
        .h(px(24.))
        .min_w(px(24.))
        .px(px(7.))
        .items_center()
        .justify_center()
        .rounded(px(12.))
        .bg(t.good.bg)
        .text_role(TextRole::Caption)
        .font_weight(FontWeight::BOLD)
        .text_color(t.good.fg)
        .child(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_follow_the_direction_of_the_list_and_stop_at_its_ends() {
        let tabs = |key, from| target(PlacesLook::Tabs, key, from, 3);
        assert_eq!((tabs("right", 0), tabs("right", 2)), (Some(1), Some(2)));
        assert_eq!((tabs("left", 2), tabs("left", 0)), (Some(1), Some(0)));
        assert_eq!((tabs("home", 2), tabs("end", 0)), (Some(0), Some(2)));
        assert_eq!(tabs("down", 0), None);
        assert_eq!(target(PlacesLook::Menu, "down", 0, 3), Some(1));
        assert_eq!(target(PlacesLook::Menu, "right", 0, 3), None);
        assert_eq!(target(PlacesLook::Menu, "down", 0, 0), None);
    }
}
