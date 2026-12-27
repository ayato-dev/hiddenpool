//! A button with an icon alone: for the few places where the icon says it all, such as
//! closing or searching. The words are in the tooltip.

use std::rc::Rc;

use gpui_kit::base::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::Callback;
use super::action::ActionLook;
use super::feedback::{Hover, focus_of, focus_ring, is_press};
use crate::motion::shade;
use crate::{Glyph, Icon, metrics, tokens};

#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: Icon,
    name: SharedString,
    small: bool,
    look: ActionLook,
    enabled: bool,
    tab_index: isize,
    on_press: Callback,
}

impl IconButton {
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
            small: false,
            look: ActionLook::Quiet,
            enabled: true,
            tab_index: 0,
            on_press: Rc::new(on_press),
        }
    }

    /// For a button among other things in a row.
    #[must_use]
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// `Tab` comes here after everything else.
    #[must_use]
    pub fn last(mut self) -> Self {
        self.tab_index = 1;
        self
    }

    /// Where it lies, if that is not an island.
    #[must_use]
    pub fn look(mut self, look: ActionLook) -> Self {
        self.look = look;
        self
    }

    #[must_use]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let hover = Hover::of(&self.id, window, cx);
        let focus = focus_of(&self.id, window, cx);
        let lit = self.enabled && hover.is_on(cx);
        let grounds = self.look.grounds(t);
        let ground = if self.enabled {
            hover.choose(grounds, cx)
        } else {
            grounds[0]
        };
        let ground = shade(&self.id, "ground", ground, window, cx);
        let ink = if lit {
            t.text.primary
        } else {
            t.text.secondary
        };
        let ink = shade(&self.id, "ink", ink, window, cx);
        let (side, radius) = if self.small {
            (metrics::CONTROL_SMALL, metrics::RADIUS_SMALL)
        } else {
            (metrics::CONTROL, metrics::RADIUS)
        };
        let ring = focus_ring(&focus, radius, window, cx);
        let on_press = self.on_press;
        let (name, selector) = (self.name.clone(), self.id.to_string());
        hover
            .track(Button::new(self.id).track_focus(&focus))
            .accessibility_label(self.name)
            .disabled(!self.enabled)
            .tab_index(self.tab_index)
            .on_click(move |click, window, cx| {
                if is_press(click) {
                    on_press(window, cx);
                }
            })
            .relative()
            .flex()
            .flex_none()
            .size(side)
            .items_center()
            .justify_center()
            .rounded(radius)
            .bg(ground)
            .text_color(ink)
            .when(!self.enabled, |this| this.opacity(0.4))
            .child(
                div()
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || selector)
                    .child(Glyph::new(self.icon, metrics::ICON)),
            )
            .children(ring)
            .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
    }
}
