//! Components of the interface (07 §19). Texts always come from the caller: this crate has none
//! of its own.
#![allow(
    missing_debug_implementations,
    reason = "elements hold closures and other elements, which have nothing to print"
)]

pub mod action;
pub mod banner;
pub mod check;
pub mod choice;
mod crowd;
pub mod dialog;
pub mod empty_state;
mod feedback;
pub mod fold;
pub mod form;
pub mod gallery;
pub mod icon_button;
pub mod line_button;
pub mod list_row;
pub mod menu;
pub mod middle;
pub mod places;
pub mod pool;
pub mod search_field;
pub mod setting_row;
mod slide;
pub mod swap;
pub mod switch;
pub mod theme_picture;
pub mod tile;
pub mod toast;
pub mod window_bar;

use std::rc::Rc;

use gpui_kit::{App, Hsla, IntoElement, Styled as _, Window, div, px};

/// What a component calls when the person acts on it.
pub type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

/// The dot that shows the colour of a group or a stage.
pub fn dot(color: Hsla) -> impl IntoElement {
    div().flex_none().size(px(10.)).rounded(px(5.)).bg(color)
}
