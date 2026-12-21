//! Modal dialogs in our sizes. gpui-kit keeps the focus inside, closes on `Esc` and returns
//! the focus to where it was.

use gpui_kit::component::dialog::Dialog;
use gpui_kit::{App, ParentElement as _, Pixels, SharedString, Styled as _, div, px};

use crate::{TextRole, TextStyled as _, metrics, tokens};

/// Side padding of what stands in a dialog. The frame itself has none, so that rows can run from
/// edge to edge.
pub const DIALOG_PADDING: Pixels = px(28.);

/// The frame of a dialog: use it inside `window.open_dialog`.
#[must_use]
pub fn framed(dialog: Dialog, width: Pixels, cx: &App) -> Dialog {
    let t = tokens(cx);
    dialog
        .close_button(false)
        .w(width)
        .p(px(0.))
        .bg(t.bg.raised)
        .border_1()
        .border_color(t.line.rope)
        .rounded(metrics::RADIUS_LARGE)
}

/// [`framed`] with a heading.
#[must_use]
pub fn titled(dialog: Dialog, title: impl Into<SharedString>, width: Pixels, cx: &App) -> Dialog {
    framed(dialog, width, cx).title(
        div()
            .px(DIALOG_PADDING)
            .pt(px(26.))
            .pb(px(12.))
            .text_role(TextRole::Panel)
            .text_color(tokens(cx).text.primary)
            .child(title.into()),
    )
}
