//! Components of the interface (07 §19). Everything that can be pressed is a cell that fills
//! its place edge to edge. Texts always come from the caller: this crate has none of its own.
#![allow(
    missing_debug_implementations,
    reason = "elements hold closures and other elements, which have nothing to print"
)]

pub mod action;
pub mod banner;
pub mod cell_list;
pub mod choice;
pub mod dialog;
pub mod empty_state;
mod feedback;
pub mod search_field;
pub mod setting_row;
pub mod switch;
pub mod theme_picture;
pub mod toast;
pub mod window_bar;

use std::rc::Rc;

use gpui_kit::{App, Window};

/// What a component calls when the person acts on it.
pub type Callback = Rc<dyn Fn(&mut Window, &mut App)>;
