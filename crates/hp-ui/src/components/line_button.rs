//! A quiet line to press at the end of the menu: for what is always at hand but seldom needed.

use std::rc::Rc;

use gpui_kit::base::Button;
use gpui_kit::{
    App, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div,
};

use super::Callback;
use super::feedback::{Hover, focus_of, focus_ring};
use super::places::menu_line;
use crate::motion::shade;
use crate::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

#[derive(IntoElement)]
pub struct LineButton {
    id: ElementId,
    icon: Icon,
    label: SharedString,
    on_press: Callback,
}

impl LineButton {
    pub fn new(
        id: impl Into<ElementId>,
        icon: Icon,
        label: impl Into<SharedString>,
        on_press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            on_press: Rc::new(on_press),
        }
    }
}

impl RenderOnce for LineButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let hover = Hover::of(&self.id, window, cx);
        let focus = focus_of(&self.id, window, cx);
        let ring = focus_ring(&focus, metrics::RADIUS_ROW, window, cx);
        let grounds = [t.bg.field.opacity(0.), t.bg.field, t.bg.hover];
        let ground = shade(&self.id, "ground", hover.choose(grounds, cx), window, cx);
        let ink = if hover.is_on(cx) {
            t.text.primary
        } else {
            t.text.tertiary
        };
        let ink = shade(&self.id, "ink", ink, window, cx);
        let on_press = self.on_press;
        let name = self.id.to_string();
        hover
            .track(Button::new(self.id).track_focus(&focus))
            .accessibility_label(self.label.clone())
            .on_click(move |_, window, cx| on_press(window, cx))
            .relative()
            .w_full()
            .h(metrics::MENU_ROW)
            .rounded(metrics::RADIUS_ROW)
            .bg(ground)
            .child(
                menu_line(Glyph::new(self.icon, metrics::ICON))
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || name)
                    .size_full()
                    .text_role(TextRole::Body)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .child(div().truncate().child(self.label)),
            )
            .children(ring)
    }
}
