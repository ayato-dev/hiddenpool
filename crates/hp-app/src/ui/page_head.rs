//! The head of a page: its sign, its name, a few words about what is here, and the one thing
//! to do on the right.

use gpui_kit::prelude::*;
use gpui_kit::{App, Div, SharedString, div, px};
use hp_ui::components::spoken;
use hp_ui::components::tile::Tile;
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::i18n;
use super::section::Section;

/// Children are the buttons on the right.
pub fn page_head(section: Section, about: Option<SharedString>, cx: &App) -> Div {
    let t = tokens(cx);
    let (icon, tone) = section.sign();
    let name = div().flex_1().min_w_0().pl(px(6.));
    // On a Mac there is no strip with buttons above the page to take the window by.
    #[cfg(target_os = "macos")]
    let name = hp_ui::components::window_bar::drags_window(name);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(metrics::GAP)
        .pb(px(8.))
        .child(Tile::new(icon, tone).size(metrics::TILE_LARGE).full(true))
        .child(
            name.child(
                div()
                    .truncate()
                    .text_role(TextRole::Title)
                    .child(spoken(i18n::text(section.name_key(), cx))),
            )
            .children(about.map(|about| {
                div()
                    .truncate()
                    .text_role(TextRole::Small)
                    .text_color(t.text.tertiary)
                    .child(spoken(about))
            })),
        )
}
