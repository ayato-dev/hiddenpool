//! The window without a system caption: what a person drags it by and the three caption
//! buttons (07 §2.1).
//!
//! On a Mac the system draws its own three buttons in the left corner; the menu of the program
//! leaves [`metrics::TRAFFIC_LIGHTS`] for them.
//!
//! GPUI answers Windows from the areas marked here: a drag area is the caption, and the buttons
//! are the real minimize, maximize and close buttons. That is why they need no click handlers
//! and why Windows 11 shows its layouts menu over the middle one.

use gpui_kit::component::TitleBar;
use gpui_kit::{
    App, Div, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, WindowControlArea,
    WindowOptions, div, px,
};
#[cfg(target_os = "macos")]
use gpui_kit::{MouseButton, MouseDownEvent, TitlebarOptions, point};

use crate::{Glyph, Icon, metrics, tokens};

/// Options for a window that draws [`WindowButtons`].
#[cfg(not(target_os = "macos"))]
#[must_use]
pub fn window_options() -> WindowOptions {
    TitleBar::window_options()
}

/// Options for a window whose buttons stand inside the menu of the program.
#[cfg(target_os = "macos")]
#[must_use]
pub fn window_options() -> WindowOptions {
    let titlebar = TitlebarOptions {
        traffic_light_position: Some(point(px(26.), px(24.))),
        ..TitleBar::title_bar_options()
    };
    WindowOptions {
        titlebar: Some(titlebar),
        ..TitleBar::window_options()
    }
}

/// Marks `area` as a place to drag the window by. The system takes every press in it for the
/// beginning of that, so a button has to lie beside the area and not inside.
#[cfg(not(target_os = "macos"))]
#[must_use]
pub fn drags_window(area: Div) -> Div {
    area.window_control_area(WindowControlArea::Drag)
}

/// Marks `area` as a place to drag the window by. The system takes every press in it for the
/// beginning of that, so a button has to lie beside the area and not inside. A double click does
/// what the person has chosen in the settings of the system.
#[cfg(target_os = "macos")]
#[must_use]
pub fn drags_window(area: Div) -> Div {
    area.window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, |event: &MouseDownEvent, window, cx| {
            // It is not a click on what lies under the area.
            cx.stop_propagation();
            if event.click_count == 2 {
                window.titlebar_double_click();
            } else {
                window.start_window_move();
            }
        })
}

/// What a screen reader calls the buttons.
#[derive(Debug, Clone)]
pub struct CaptionNames {
    pub minimize: SharedString,
    pub maximize: SharedString,
    pub restore: SharedString,
    pub close: SharedString,
}

/// Fills the height of the bar.
#[derive(Debug, IntoElement)]
pub struct WindowButtons {
    names: CaptionNames,
}

impl WindowButtons {
    #[must_use]
    pub fn new(names: CaptionNames) -> Self {
        Self { names }
    }
}

impl RenderOnce for WindowButtons {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let names = self.names;
        let (middle, middle_name) = if window.is_maximized() {
            (Icon::Restore, names.restore)
        } else {
            (Icon::Maximize, names.maximize)
        };
        div()
            .flex()
            .flex_none()
            .h_full()
            .items_center()
            .gap(px(2.))
            .child(caption_button(
                Icon::Minimize,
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
                Icon::Close,
                names.close,
                WindowControlArea::Close,
                cx,
            ))
    }
}

fn caption_button(
    icon: Icon,
    name: SharedString,
    area: WindowControlArea,
    cx: &App,
) -> impl IntoElement {
    let t = tokens(cx);
    let hover = if matches!(area, WindowControlArea::Close) {
        t.signal.bg
    } else {
        t.bg.pressed
    };
    div()
        .id(name.clone())
        .role(Role::Button)
        .aria_label(name)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(metrics::CAPTION_BUTTON)
        .h(px(30.))
        .rounded(metrics::RADIUS_SMALL)
        .text_color(t.text.secondary)
        .hover(move |style| style.bg(hover))
        .window_control_area(area)
        .child(Glyph::new(icon, metrics::ICON_SMALL))
}
