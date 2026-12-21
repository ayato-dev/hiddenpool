//! Components of the interface (07 §19). Texts always come from the caller: this crate has no
//! strings of its own.
#![allow(
    missing_debug_implementations,
    reason = "elements hold closures and other elements, which have nothing to print"
)]

pub mod banner;
pub mod button;
pub mod choice;
pub mod dialog;
pub mod empty_state;
pub mod nav_list;
pub mod page;
pub mod rope;
pub mod search_field;
pub mod setting_row;
pub mod toast;
pub mod window_bar;

use std::rc::Rc;

use gpui_kit::{App, Window};

/// What a component calls when the person acts on it.
pub type Action = Rc<dyn Fn(&mut Window, &mut App)>;
