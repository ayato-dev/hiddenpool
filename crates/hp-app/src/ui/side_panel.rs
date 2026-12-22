//! The panel at the right side of a page, the same on all of them.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, KeyDownEvent, Window, div};
use hp_ui::{metrics, tokens};

/// Whether the panel leaves the list of the page enough room. If not, it lies over the list.
pub fn fits_beside(window: &Window) -> bool {
    window.viewport_size().width - metrics::SIDE_PANEL >= metrics::BESIDE_PANEL
}

/// `close` is what Escape does.
pub fn side_panel(
    content: AnyElement,
    close: impl Fn(&mut Window, &mut App) + 'static,
    window: &Window,
    cx: &App,
) -> Div {
    let t = tokens(cx);
    div()
        .flex()
        .flex_col()
        .flex_none()
        .h_full()
        .w(metrics::SIDE_PANEL)
        .bg(t.bg.cell)
        .border_l_1()
        .border_color(t.line.cell)
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                close(window, cx);
                cx.stop_propagation();
            }
        })
        .when(!fits_beside(window), |this| {
            this.absolute()
                .top_0()
                .right_0()
                .occlude()
                .border_color(t.text.primary)
        })
        .child(content)
}
