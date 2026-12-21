//! The search field in the head of a page.

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{App, Entity, SharedString, Styled as _};

use crate::assets::icon;
use crate::{TextRole, TextStyled as _, metrics, tokens};

/// `name` is what a screen reader calls the field; the placeholder belongs to `state`.
pub fn search_field(state: &Entity<InputState>, name: impl Into<SharedString>, cx: &App) -> Input {
    let t = tokens(cx);
    Input::new(state)
        .large()
        .cleanable(true)
        .aria_label(name)
        .prefix(icon(IconName::Search, metrics::ICON_SMALL, t.text.tertiary))
        .w(metrics::SEARCH)
        .h(metrics::CONTROL)
        .text_role(TextRole::Body)
}
