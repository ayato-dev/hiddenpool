//! Questions and small tasks in the middle of the screen. gpui-kit keeps the focus inside,
//! closes on `Esc` and returns the focus to where it was.

use gpui_kit::component::dialog::{Dialog, DialogEntrance};
use gpui_kit::{App, Div, ParentElement as _, Pixels, SharedString, Styled as _, div, px};

use crate::{TextRole, TextStyled as _, metrics, tokens};

/// The frame of a dialog: use it inside `window.open_dialog`.
#[must_use]
pub fn framed(dialog: Dialog, width: Pixels, cx: &App) -> Dialog {
    let t = tokens(cx);
    dialog
        .close_button(false)
        // `Enter` belongs to the field or the button that has the focus. By itself the dialog
        // would take it for a yes and close, whatever is written in it.
        .on_ok(|_, _, _| false)
        .entrance(DialogEntrance::FadeSlide)
        .w(width)
        .p(metrics::WINDOW_SPACE)
        .bg(t.bg.island)
}

/// [`framed`] with a heading.
#[must_use]
pub fn titled(dialog: Dialog, title: impl Into<SharedString>, width: Pixels, cx: &App) -> Dialog {
    framed(dialog, width, cx).centered().title(
        div()
            .pb(px(8.))
            .text_role(TextRole::Panel)
            .text_color(tokens(cx).text.primary)
            .child(title.into()),
    )
}

/// Where the buttons of a window stand: the main one last, taking the room that is left.
#[must_use]
pub fn foot() -> Div {
    div().flex().flex_none().gap(metrics::GAP).pt(px(22.))
}
