//! The section "Proxies" (07 §4).

mod add;
mod details;
mod entries;
pub mod pick;
mod screen;
mod store;
mod subscriptions;
#[cfg(all(test, feature = "test-support"))]
mod tests;
pub mod words;

use gpui_kit::{AnyElement, App, ElementId, IntoElement as _, Window};
use hp_domain::RouteId;
use hp_ui::components::form::FieldButton;
use hp_ui::metrics;

pub use screen::ProxiesScreen;
pub use store::{Changed, Checked, ProxiesStore};

/// The proxy of a profile with its flag, as the value of a form row.
pub fn field(
    id: impl Into<ElementId>,
    route: RouteId,
    cx: &App,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> FieldButton {
    FieldButton::new(id, words::name(route, cx), press).picture(flag(route, cx))
}

/// The window for a new proxy over another one, for a picture.
#[cfg(feature = "test-support")]
pub fn pretend_add_over(window: &mut Window, cx: &mut App) {
    add::open(|_, _, _| {}, window, cx);
}

/// A small flag of where a route goes online from; nothing before the first check.
pub fn flag(route: RouteId, cx: &App) -> Option<AnyElement> {
    let place = crate::ui::Ui::global(cx).proxies.read(cx).place(route)?;
    Some(hp_ui::Flag::new(place.country.clone(), metrics::FLAG_SMALL).into_any_element())
}
