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
pub(crate) mod crowd;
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
pub mod progress;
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

use gpui_kit::{App, Hsla, IntoElement, Pixels, Styled as _, Window, div, px};

/// The layer of what belongs to the window itself: its buttons can always be pressed. The kit gives
/// a dialog the number of all dialogs opened before it, so no layer it knows stays above them.
pub const WINDOW_LAYER: usize = usize::MAX - 1;
/// The layer of menus, above everything they can be opened in.
const MENU_LAYER: usize = usize::MAX;

/// What a component calls when the person acts on it.
pub type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

/// How wide the dot of a group or a stage is.
pub const DOT: Pixels = px(10.);

/// The dot that shows the colour of a group or a stage.
pub fn dot(color: Hsla) -> impl IntoElement {
    div().flex_none().size(DOT).rounded(DOT / 2.).bg(color)
}
