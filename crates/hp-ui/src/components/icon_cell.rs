//! A cell with an icon instead of words: for the few places where the icon says it all and a
//! word would not fit. The words are in the tooltip.

use std::rc::Rc;

use gpui_kit::base::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, IntoElement, ParentElement as _, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};

use super::Callback;
use super::feedback::{Hover, focus_frame, focus_of};
use crate::{Icon, PixelIcon, metrics, tokens};

/// Fills the height of its parent.
#[derive(IntoElement)]
pub struct IconCell {
    id: ElementId,
    icon: Icon,
    name: SharedString,
    size: Pixels,
    enabled: bool,
    on_press: Callback,
}

impl IconCell {
    pub fn new(
        id: impl Into<ElementId>,
        icon: Icon,
        name: impl Into<SharedString>,
        on_press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            name: name.into(),
            size: metrics::ICON_SMALL,
            enabled: true,
            on_press: Rc::new(on_press),
        }
    }

    /// For an icon with details that are lost at the small size.
    #[must_use]
    pub fn large(mut self) -> Self {
        self.size = metrics::ICON;
        self
    }

    #[must_use]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

impl RenderOnce for IconCell {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let hover = Hover::of(&self.id, window, cx);
        let focus = focus_of(&self.id, window, cx);
        let frame = focus_frame(&focus, window, cx);
        let on_press = self.on_press;
        let name = self.name.clone();
        let enabled = self.enabled;
        let lit = enabled && hover.is_on(cx);
        hover
            .track(Button::new(self.id).track_focus(&focus))
            .accessibility_label(self.name)
            .disabled(!enabled)
            .on_click(move |_, window, cx| on_press(window, cx))
            .relative()
            .flex()
            .flex_none()
            .h_full()
            .w(metrics::SECTION_BAR)
            .items_center()
            .justify_center()
            .text_color(match (enabled, lit) {
                (false, _) => t.line.cell,
                (true, false) => t.text.secondary,
                (true, true) => t.text.primary,
            })
            .when(lit, |this| this.bg(t.bg.hover))
            .child(PixelIcon::new(self.icon, self.size))
            .children(frame)
            .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
    }
}
