//! Menus: of a cell that opens one and of anything under the right mouse button. gpui-kit
//! places them, walks them with the keys and closes them.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{
    ContextMenu, ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement,
    Pixels, RenderOnce, SharedString, Styled, Window, div, px,
};

use super::{Callback, swatch};
use crate::{Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

const MIN_WIDTH: Pixels = px(220.);
const MAX_HEIGHT: Pixels = px(420.);

/// Makes the entries each time the menu opens, so they are never out of date.
pub type Entries = Rc<dyn Fn(&App) -> Vec<MenuEntry>>;

#[derive(Clone)]
pub struct MenuEntry(Kind);

#[derive(Clone)]
enum Kind {
    Separator,
    Item(Item),
    Menu {
        label: SharedString,
        entries: Entries,
    },
}

#[derive(Clone)]
struct Item {
    label: SharedString,
    color: Option<Hsla>,
    keys: Option<SharedString>,
    chosen: bool,
    danger: bool,
    enabled: bool,
    run: Callback,
}

impl MenuEntry {
    pub fn item(
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self(Kind::Item(Item {
            label: label.into(),
            color: None,
            keys: None,
            chosen: false,
            danger: false,
            enabled: true,
            run: Rc::new(run),
        }))
    }

    pub fn separator() -> Self {
        Self(Kind::Separator)
    }

    pub fn menu(label: impl Into<SharedString>, entries: Entries) -> Self {
        Self(Kind::Menu {
            label: label.into(),
            entries,
        })
    }

    fn with(mut self, change: impl FnOnce(&mut Item)) -> Self {
        if let Kind::Item(item) = &mut self.0 {
            change(item);
        }
        self
    }

    /// A square of this colour before the label.
    #[must_use]
    pub fn color(self, color: Hsla) -> Self {
        self.with(|item| item.color = Some(color))
    }

    /// The shortcut that does the same.
    #[must_use]
    pub fn keys(self, keys: Option<SharedString>) -> Self {
        self.with(|item| item.keys = keys)
    }

    #[must_use]
    pub fn chosen(self, chosen: bool) -> Self {
        self.with(|item| item.chosen = chosen)
    }

    /// Takes something away.
    #[must_use]
    pub fn danger(self) -> Self {
        self.with(|item| item.danger = true)
    }

    #[must_use]
    pub fn enabled(self, enabled: bool) -> Self {
        self.with(|item| item.enabled = enabled)
    }
}

fn fill(
    menu: PopupMenu,
    entries: &Entries,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let menu = menu.min_w(MIN_WIDTH).max_h(MAX_HEIGHT).scrollable(true);
    entries(cx)
        .into_iter()
        .fold(menu, |menu, entry| match entry.0 {
            Kind::Separator => menu.separator(),
            Kind::Item(item) => menu.item(item.into_kit()),
            Kind::Menu { label, entries } => {
                menu.submenu(label, window, cx, move |menu, window, cx| {
                    fill(menu, &entries, window, cx)
                })
            }
        })
}

impl Item {
    fn into_kit(self) -> PopupMenuItem {
        let Self {
            label,
            color,
            keys,
            chosen,
            danger,
            enabled,
            run,
        } = self;
        let name = label.clone();
        PopupMenuItem::element(move |_, cx| {
            let t = tokens(cx);
            div()
                .flex()
                .w_full()
                .h(px(32.))
                .items_center()
                .gap(px(10.))
                .text_role(TextRole::Body)
                .when(danger, |this| this.text_color(t.signal.fg))
                .children(color.map(swatch))
                .child(div().flex_1().whitespace_nowrap().child(label.clone()))
                .children(
                    keys.clone()
                        .map(|keys| div().pl(px(24.)).text_role(TextRole::Caption).child(keys)),
                )
        })
        .accessibility_label(name)
        .checked(chosen)
        .disabled(!enabled)
        .on_click(move |_, window, cx| run(window, cx))
    }
}

/// Opens `entries` under the right mouse button and with `Shift+F10`.
pub fn context_menu<E>(element: E, entries: Entries) -> ContextMenu<E>
where
    E: InteractiveElement + ParentElement + Styled,
{
    element.context_menu(move |menu, window, cx| fill(menu, &entries, window, cx))
}

/// A cell that opens a menu below itself. The kit wraps it in an element that knows nothing of
/// the parent, so the cell is told its size; by default it is the value of a form row.
#[derive(IntoElement)]
pub struct MenuCell {
    id: ElementId,
    name: SharedString,
    content: AnyElement,
    arrow: bool,
    width: Pixels,
    height: Pixels,
    entries: Entries,
}

impl MenuCell {
    /// `name` is what a screen reader says; `content` is what the cell shows.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        content: impl IntoElement,
        entries: Entries,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            content: content.into_any_element(),
            arrow: true,
            width: metrics::SIDE_PANEL - metrics::FORM_NAME - px(1.),
            height: metrics::FORM_ROW - px(1.),
            entries,
        }
    }

    #[must_use]
    pub fn size(mut self, width: Pixels, height: Pixels) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// An icon that everybody knows as a menu needs no arrow.
    #[must_use]
    pub fn icon(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        icon: Icon,
        entries: Entries,
    ) -> Self {
        Self {
            arrow: false,
            ..Self::new(id, name, PixelIcon::new(icon, metrics::ICON_SMALL), entries)
        }
    }
}

impl RenderOnce for MenuCell {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let entries = self.entries;
        Button::new(self.id)
            .ghost()
            .accessibility_label(self.name)
            .h(self.height)
            .w(self.width)
            .px(px(12.))
            .child(
                div()
                    .flex()
                    .size_full()
                    .items_center()
                    .gap(px(10.))
                    .when(!self.arrow, Styled::justify_center)
                    .child(self.content)
                    .when(self.arrow, |this| {
                        this.child(
                            div()
                                .ml_auto()
                                .text_color(t.text.tertiary)
                                .child(PixelIcon::new(Icon::Down, metrics::ICON_SMALL)),
                        )
                    }),
            )
            .dropdown_menu(move |menu, window, cx| fill(menu, &entries, window, cx))
    }
}
