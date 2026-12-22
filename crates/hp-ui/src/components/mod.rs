//! Components of the interface (07 §19). Everything that can be pressed is a cell that fills
//! its place edge to edge. Texts always come from the caller: this crate has none of its own.
#![allow(
    missing_debug_implementations,
    reason = "elements hold closures and other elements, which have nothing to print"
)]

pub mod action;
pub mod banner;
pub mod cell_list;
pub mod check;
pub mod choice;
pub mod dialog;
pub mod empty_state;
mod feedback;
pub mod fold;
pub mod form;
pub mod icon_cell;
pub mod list_row;
pub mod menu;
pub mod search_field;
pub mod setting_row;
pub mod switch;
pub mod theme_picture;
pub mod toast;
pub mod window_bar;

use std::rc::Rc;

use gpui_kit::{App, Hsla, IntoElement, Styled as _, Window, div, px};

/// What a component calls when the person acts on it.
pub type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

/// The square that shows the colour of a group or a stage.
pub fn swatch(color: Hsla) -> impl IntoElement {
    div().flex_none().size(px(10.)).bg(color)
}
