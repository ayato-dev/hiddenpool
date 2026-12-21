//! The strip a person drags the window by, with the three caption buttons (07 §2.1).
//!
//! The window has no system caption, so GPUI answers Windows from the areas marked here: the
//! strip is the caption, and the buttons are the real minimize, maximize and close buttons.
//! That is why they need no click handlers and why Windows 11 shows its layouts menu over the
//! middle one.

use gpui_kit::component::{Icon, TitleBar};
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, WindowControlArea, WindowOptions, div,
    px,
};

use crate::{metrics, tokens};

/// Options for a window that draws [`WindowBar`].
#[must_use]
pub fn window_options() -> WindowOptions {
    TitleBar::window_options()
}

/// What a screen reader calls the buttons.
#[derive(Debug, Clone)]
pub struct CaptionNames {
    pub minimize: SharedString,
    pub maximize: SharedString,
    pub restore: SharedString,
    pub close: SharedString,
}

#[derive(Debug, IntoElement)]
pub struct WindowBar {
    names: CaptionNames,
}

impl WindowBar {
    #[must_use]
    pub fn new(names: CaptionNames) -> Self {
        Self { names }
    }
}

impl RenderOnce for WindowBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let names = self.names;
        let (middle, middle_name) = if window.is_maximized() {
            ("icons/window-restore.svg", names.restore)
        } else {
            ("icons/window-maximize.svg", names.maximize)
        };
        div()
            .flex()
            .flex_none()
            .h(metrics::WINDOW_BAR)
            .child(
                div()
                    .id("window-drag")
                    .flex_1()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(caption_button(
                "icons/window-minimize.svg",
                names.minimize,
                WindowControlArea::Min,
                cx,
            ))
            .child(caption_button(
                middle,
                middle_name,
                WindowControlArea::Max,
                cx,
            ))
            .child(caption_button(
                "icons/window-close.svg",
                names.close,
                WindowControlArea::Close,
                cx,
            ))
    }
}

fn caption_button(
    glyph: &'static str,
    name: SharedString,
    area: WindowControlArea,
    cx: &App,
) -> impl IntoElement {
    let t = tokens(cx);
    let hover = if matches!(area, WindowControlArea::Close) {
        t.signal.bg
    } else {
        t.bg.hover
    };
    div()
        .id(glyph)
        .role(Role::Button)
        .aria_label(name)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(metrics::CAPTION_BUTTON)
        .h_full()
        .hover(move |style| style.bg(hover))
        .active(|style| style.bg(t.bg.pressed))
        .window_control_area(area)
        .child(
            Icon::empty()
                .path(glyph)
                .size(px(16.))
                .text_color(t.text.secondary),
        )
}
