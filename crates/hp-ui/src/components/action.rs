//! The buttons of HiddenPool (07 §19): words, and an icon before them.

use std::rc::Rc;

use gpui_kit::base::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, Styled as _, Window, div, px,
};

use super::Callback;
use super::feedback::{Hover, focus_of, focus_ring};
use crate::motion::shade;
use crate::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionLook {
    /// The one thing to press on a page or in a window.
    Main,
    /// Everything else, on an island.
    Quiet,
    /// Everything else, on the ground between the islands.
    Raised,
    /// It costs the person something, and they should see it before they press.
    Warning,
}

/// As wide as its words, unless it is told to fill its parent.
#[derive(IntoElement)]
pub struct Action {
    id: ElementId,
    label: SharedString,
    icon: Option<Icon>,
    look: ActionLook,
    small: bool,
    wide: bool,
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
            small: false,
            wide: false,
            on_press: Rc::new(on_press),
        }
    }

    /// Before the label.
    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// For a button among other things in a row.
    #[must_use]
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// Takes all the width its parent has left.
    #[must_use]
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }
}

impl RenderOnce for Action {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let hover = Hover::of(&self.id, window, cx);
        let focus = focus_of(&self.id, window, cx);
        let (grounds, text) = match self.look {
            ActionLook::Main => (t.accent.grounds(), t.accent.on),
            ActionLook::Quiet => ([t.bg.field, t.bg.hover, t.bg.pressed], t.text.primary),
            ActionLook::Raised => ([t.bg.island, t.bg.field, t.bg.hover], t.text.primary),
            ActionLook::Warning => {
                let ground = t.signal.bg;
                let over = ground.blend(t.signal.fg.opacity(0.12));
                let pressed = ground.blend(t.signal.fg.opacity(0.2));
                ([ground, over, pressed], t.signal.fg)
            }
        };
        let background = hover.choose(grounds, cx);
        let background = shade(&self.id, "ground", background, window, cx);
        let (height, side, radius) = if self.small {
            (metrics::CONTROL_SMALL, px(14.), px(12.))
        } else {
            (metrics::CONTROL, px(20.), metrics::RADIUS)
        };
        let ring = focus_ring(&focus, radius, window, cx);
        let on_press = self.on_press;
        let name = self.id.to_string();
        hover
            .track(Button::new(self.id).track_focus(&focus))
            .accessibility_label(self.label.clone())
            .on_click(move |_, window, cx| on_press(window, cx))
            .relative()
            .h(height)
            .rounded(radius)
            .bg(background)
            .map(|this| {
                if self.wide {
                    this.flex_1().min_w_0()
                } else {
                    this.flex_none()
                }
            })
            .child(
                div()
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || name)
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(9.))
                    .px(side)
                    .whitespace_nowrap()
                    .text_role(TextRole::BodyStrong)
                    .text_color(text)
                    .children(self.icon.map(|icon| Glyph::new(icon, px(18.))))
                    .child(self.label),
            )
            .children(ring)
    }
}
