//! Cells that do something when pressed (07 §2.1): the buttons of HiddenPool.

use std::rc::Rc;

use gpui_kit::base::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::Callback;
use super::feedback::{Hover, cover, focus_frame, focus_of};
use crate::{Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionLook {
    /// The one thing to press on a page or in a dialog: yellow all the time.
    Main,
    /// Looks like the page and turns yellow under the pointer.
    Quiet,
}

/// Fills the height of its parent. Give the parent a height, not the action.
#[derive(IntoElement)]
pub struct Action {
    id: ElementId,
    label: SharedString,
    icon: Option<Icon>,
    look: ActionLook,
    on_press: Callback,
}

impl Action {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        look: ActionLook,
        on_press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            look,
            on_press: Rc::new(on_press),
        }
    }

    /// Before the label.
    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
}

impl RenderOnce for Action {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let hover = Hover::of(&self.id, window, cx);
        let focus = focus_of(&self.id, window, cx);
        let covered = hover.is_on(cx) && self.look == ActionLook::Quiet;
        let (background, text) = match self.look {
            ActionLook::Main => (Some(t.accent.fill), t.accent.on),
            ActionLook::Quiet if covered => (None, t.accent.on),
            ActionLook::Quiet => (None, t.text.primary),
        };
        let layer = cover(&self.id, covered, window, cx);
        let frame = focus_frame(&focus, window, cx);
        let on_press = self.on_press;
        let name = self.id.to_string();
        hover
            .track(Button::new(self.id).track_focus(&focus))
            .accessibility_label(self.label.clone())
            .on_click(move |_, window, cx| on_press(window, cx))
            .relative()
            .h_full()
            .when_some(background, gpui_kit::Styled::bg)
            .child(layer)
            .child(
                div()
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || name)
                    .relative()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .px(metrics::CELL)
                    .whitespace_nowrap()
                    .text_role(TextRole::BodyStrong)
                    .text_color(text)
                    .children(
                        self.icon
                            .map(|icon| PixelIcon::new(icon, metrics::ICON_SMALL)),
                    )
                    .child(self.label),
            )
            .children(frame)
            // The words give way under the finger by one pixel.
            .active(|style| style.pt(px(2.)))
    }
}
