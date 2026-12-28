//! Components of the interface (07 §19). Texts always come from the caller: this crate has none
//! of its own.
#![allow(
    missing_debug_implementations,
    reason = "elements hold closures and other elements, which have nothing to print"
)]

pub mod action;
pub mod banner;
pub mod bare_button;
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

use gpui_kit::{
    App, Div, Hsla, IntoElement, ParentElement as _, Pixels, SharedString, Styled as _, Text,
    Window, div, px,
};

use crate::{TextRole, TextStyled as _, tokens};

/// The layer of what belongs to the window itself: its buttons can always be pressed. The kit gives
/// a dialog the number of all dialogs opened before it, so no layer it knows stays above them.
pub const WINDOW_LAYER: usize = usize::MAX - 1;
/// The layer of menus, above everything they can be opened in.
const MENU_LAYER: usize = usize::MAX;

/// What a component calls when the person acts on it.
pub type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Words for a screen reader too: a plain string is only painted. The same words may not stand
/// twice in one part of a window.
pub fn spoken(words: impl Into<SharedString>) -> Text {
    let words = words.into();
    Text::new(words.clone().into(), words)
}

/// What a screen reader calls something that has a value: `Proxy: Tokyo`.
pub fn named(name: &str, value: &str) -> SharedString {
    if value.is_empty() {
        name.to_owned().into()
    } else {
        format!("{name}: {value}").into()
    }
}

/// A few sentences in a window or in a question.
pub fn words(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_role(TextRole::Body)
        .text_color(tokens(cx).text.secondary)
        .child(spoken(text))
}

/// How wide the dot of a group or a stage is.
pub const DOT: Pixels = px(10.);

/// The dot that shows the colour of a group or a stage.
pub fn dot(color: Hsla) -> impl IntoElement {
    div().flex_none().size(DOT).rounded(DOT / 2.).bg(color)
}
