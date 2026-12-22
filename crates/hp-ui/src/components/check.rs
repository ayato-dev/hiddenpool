//! The box of a chosen row.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, IntoElement, ParentElement as _, RenderOnce, Styled as _, Window, div, px};

use crate::{Icon, PixelIcon, metrics, tokens};

/// Only the picture: the row around it is what one presses.
#[derive(Debug, IntoElement)]
pub struct CheckBox {
    checked: bool,
}

impl CheckBox {
    #[must_use]
    pub fn new(checked: bool) -> Self {
        Self { checked }
    }
}

impl RenderOnce for CheckBox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .flex_none()
            .size(px(20.))
            .items_center()
            .justify_center()
            .border(px(2.))
            .border_color(t.text.primary)
            .when(self.checked, |this| {
                this.bg(t.accent.fill)
                    .text_color(t.accent.on)
                    .child(PixelIcon::new(Icon::Check, metrics::ICON_SMALL))
            })
    }
}
