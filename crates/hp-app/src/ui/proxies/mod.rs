//! The section "Proxies" (07 §4).

mod add;
mod details;
mod entries;
pub mod pick;
mod screen;
mod store;
#[cfg(all(test, feature = "test-support"))]
mod tests;
pub mod words;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use hp_domain::RouteId;
use hp_ui::{Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

pub use screen::ProxiesScreen;
pub use store::ProxiesStore;

/// The proxy of a profile with its flag, as the value of a form row.
pub fn cell(
    id: impl Into<ElementId>,
    route: RouteId,
    cx: &App,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    cell_with(id, words::name(route, cx), flag(route, cx), cx, press)
}

pub fn cell_with(
    id: impl Into<ElementId>,
    name: SharedString,
    picture: Option<AnyElement>,
    cx: &App,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let t = tokens(cx);
    div()
        .id(id)
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(10.))
        .px(px(12.))
        .cursor_pointer()
        .hover(|this| this.bg(t.bg.hover))
        .on_click(move |_, window, cx| press(window, cx))
        .children(picture)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_role(TextRole::Body)
                .child(name),
        )
        .child(
            div()
                .flex_none()
                .text_color(t.text.tertiary)
                .child(PixelIcon::new(Icon::Down, metrics::ICON_SMALL)),
        )
        .map(IntoElement::into_any_element)
}

/// A small flag of where a proxy is; nothing for the direct way and before the first check.
pub fn flag(route: RouteId, cx: &App) -> Option<AnyElement> {
    let store = crate::ui::Ui::global(cx).proxies.read(cx);
    let last = store.card(route)?.last_check.as_ref()?;
    let country = last.place.as_ref()?.country.clone();
    Some(hp_ui::Flag::new(country, metrics::FLAG_SMALL).into_any_element())
}
