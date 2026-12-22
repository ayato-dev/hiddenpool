//! Modal dialogs in our look. gpui-kit keeps the focus inside, closes on `Esc` and returns the
//! focus to where it was.

use gpui_kit::component::dialog::Dialog;
use gpui_kit::{App, ParentElement as _, Pixels, SharedString, Styled as _, div, px};

use crate::{TextRole, TextStyled as _, metrics, tokens};

/// The frame of a dialog: use it inside `window.open_dialog`. It has no padding, so that rows
/// and cells run from edge to edge.
#[must_use]
pub fn framed(dialog: Dialog, width: Pixels, cx: &App) -> Dialog {
    let t = tokens(cx);
    dialog
        .close_button(false)
        // `Enter` belongs to the field or the button that has the focus. By itself the dialog
        // would take it for a yes and close, whatever is written in it.
        .on_ok(|_, _, _| false)
        .w(width)
        .p(px(0.))
        .bg(t.bg.page)
        .border_1()
        .border_color(t.text.primary)
}

/// [`framed`] with a heading.
#[must_use]
pub fn titled(dialog: Dialog, title: impl Into<SharedString>, width: Pixels, cx: &App) -> Dialog {
    framed(dialog, width, cx).centered().title(
        div()
            .px(metrics::CELL)
            .pt(px(22.))
            .pb(px(18.))
            .text_role(TextRole::Panel)
            .text_color(tokens(cx).text.primary)
            .child(title.into()),
    )
}
