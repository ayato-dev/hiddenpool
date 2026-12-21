//! A vertical list of places to go: the side menu and the sections of the settings (07 §2.2,
//! §8.1). `Tab` stops once, at the current item; arrows walk the items; `Enter`, `Space` or a
//! click opens one.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ThemeStyled as _, tooltip::Tooltip};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use crate::assets::icon;
use crate::{TextRole, TextStyled as _, child_id, metrics, tokens};

/// How the list shows its items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavLook {
    /// The side menu: icons, and the current item on a plate.
    Menu,
    /// Sections of a page: words, and the current one underlined like a tab.
    Sections,
}

#[derive(Debug, Clone)]
pub struct NavItem {
    pub icon: Option<IconName>,
    pub label: SharedString,
    /// The shortcut shown in the tooltip, such as `Ctrl+2`.
    pub keys: Option<SharedString>,
}

type OnSelect = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct NavList {
    id: SharedString,
    name: SharedString,
    items: Vec<NavItem>,
    current: Option<usize>,
    focus: FocusHandle,
    look: NavLook,
    on_select: OnSelect,
}

impl NavList {
    /// `name` is what a screen reader calls the list. `focus` belongs to the current item, so
    /// whoever holds it can bring the keyboard here.
    pub fn new(
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        focus: &FocusHandle,
        on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            items: Vec::new(),
            current: None,
            focus: focus.clone(),
            look: NavLook::Menu,
            on_select: Rc::new(on_select),
        }
    }

    #[must_use]
    pub fn items(mut self, items: impl IntoIterator<Item = NavItem>) -> Self {
        self.items = items.into_iter().collect();
        self
    }

    /// The item that is open; `None` when the list does not show it.
    #[must_use]
    pub fn current(mut self, current: Option<usize>) -> Self {
        self.current = current;
        self
    }

    #[must_use]
    pub fn look(mut self, look: NavLook) -> Self {
        self.look = look;
        self
    }

    /// One handle per item; the current one uses the handle of the owner.
    fn handles(&self, window: &mut Window, cx: &mut App) -> Vec<FocusHandle> {
        let stop = self.current.unwrap_or(0);
        (0..self.items.len())
            .map(|ix| {
                let handle = if ix == stop {
                    self.focus.clone()
                } else {
                    let key = ElementId::from(child_id(&self.id, format_args!("focus-{ix}")));
                    window
                        .use_keyed_state(key, cx, |_, cx| cx.focus_handle())
                        .read(cx)
                        .clone()
                };
                handle.tab_stop(ix == stop)
            })
            .collect()
    }
}

/// Where a key takes the focus from item `from` of `count`.
fn target(key: &str, from: usize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    match key {
        "up" => Some(from.saturating_sub(1)),
        "down" => Some((from + 1).min(last)),
        "home" => Some(0),
        "end" => Some(last),
        _ => None,
    }
}

impl RenderOnce for NavList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handles = self.handles(window, cx);
        let count = self.items.len();
        let on_select = self.on_select;
        let items: Vec<AnyElement> = self
            .items
            .into_iter()
            .zip(&handles)
            .enumerate()
            .map(|(ix, (item, handle))| {
                let on_select = Rc::clone(&on_select);
                nav_item(
                    child_id(&self.id, ix),
                    item,
                    self.current == Some(ix),
                    self.look,
                    handle,
                    window,
                    cx,
                    move |window, cx| on_select(ix, window, cx),
                )
            })
            .collect();
        let on_key = move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            let Some(from) = handles.iter().position(|handle| handle.is_focused(window)) else {
                return;
            };
            if let Some(to) = target(&event.keystroke.key, from, count) {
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
            .flex_col()
            .gap(px(2.))
            .children(items)
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "a private piece of the list above, called once"
)]
fn nav_item(
    id: SharedString,
    item: NavItem,
    current: bool,
    look: NavLook,
    focus: &FocusHandle,
    window: &Window,
    cx: &App,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let t = tokens(cx);
    let (glyph, text, role) = if current {
        (t.accent.fill, t.text.primary, TextRole::BodyStrong)
    } else {
        (t.text.secondary, t.text.secondary, TextRole::Body)
    };
    let show_focus = focus.is_focused(window) && window.last_input_was_keyboard();
    div()
        .id(id)
        .track_focus(focus)
        .role(Role::Button)
        .aria_label(item.label.clone())
        .aria_selected(current)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(12.))
        .rounded(metrics::RADIUS)
        .text_role(role)
        .text_color(text)
        .map(|this| match look {
            NavLook::Menu => this
                .h(metrics::NAV_ITEM)
                .px(px(12.))
                .when(current, |this| this.bg(t.bg.selected)),
            NavLook::Sections => this.h(metrics::CONTROL),
        })
        .when(!current, |this| {
            this.hover(|style| style.text_color(t.text.primary))
        })
        .when(show_focus, |this| this.focus_ring_style(window, cx))
        .when_some(item.keys, |this, keys| {
            this.tooltip(move |window, cx| Tooltip::new(keys.clone()).build(window, cx))
        })
        .on_click(move |_, window, cx| on_open(window, cx))
        .when_some(item.icon, |this, name| {
            this.child(icon(name, metrics::ICON, glyph))
        })
        .child(
            div()
                .when(look == NavLook::Sections, |this| {
                    let line = if current {
                        t.accent.fill
                    } else {
                        t.accent.fill.opacity(0.)
                    };
                    this.pt(px(4.))
                        .pb(px(3.))
                        .border_b(px(3.))
                        .border_color(line)
                })
                .child(item.label),
        )
        .into_any_element()
}
