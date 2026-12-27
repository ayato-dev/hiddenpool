//! The box of a chosen row, and a row that is on or off as a whole.

use gpui_kit::base::{Checkbox, CheckboxState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled as _, Window, div, px,
};

use super::choice::Choices;
use super::feedback::{Hover, focus_of, focus_ring};
use super::form::END_SPACE;
use crate::motion::{arrive, shade};
use crate::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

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
            .size(px(24.))
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .map(|this| {
                if self.checked {
                    this.bg(t.accent.fill)
                        .text_color(t.accent.on)
                        .child(Glyph::new(Icon::Check, metrics::ICON_SMALL))
                } else {
                    this.border(px(2.)).border_color(t.line.control)
                }
            })
    }
}

type OnChange = Box<dyn Fn(bool, &mut Window, &mut App)>;

/// A press anywhere on it changes its box, and so does the space bar. It lies on a ground of
/// its own like a field, so that its edges are seen before the pointer is over it.
#[derive(IntoElement)]
pub struct CheckRow {
    id: ElementId,
    name: SharedString,
    checked: bool,
    enabled: bool,
    children: Vec<AnyElement>,
    below: Option<Choices>,
    on_change: OnChange,
}

impl CheckRow {
    /// `name` is what a screen reader calls the row. A row without children shows it as well.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        checked: bool,
        on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            checked,
            enabled: true,
            children: Vec::new(),
            below: None,
            on_change: Box::new(on_change),
        }
    }

    #[must_use]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// What there is to choose about it, on the same ground.
    #[must_use]
    pub fn below(mut self, choices: Option<Choices>) -> Self {
        self.below = choices;
        self
    }
}

impl ParentElement for CheckRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for CheckRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let hover = Hover::of(&self.id, window, cx);
        let focus = focus_of(&self.id, window, cx);
        let ring = focus_ring(&focus, metrics::RADIUS, window, cx);
        let grounds = [t.bg.field, t.bg.hover, t.bg.pressed];
        let ground = if self.enabled {
            hover.choose(grounds, cx)
        } else {
            grounds[0]
        };
        let ground = shade(&self.id, "ground", ground, window, cx);
        let on_change = self.on_change;
        let selector = self.id.to_string();
        let below = self.below.map(|choices| {
            let choices = div()
                .flex()
                .px(END_SPACE)
                .pb(END_SPACE)
                .child(choices.in_line());
            arrive(choices, (self.id.clone(), "below"), window, cx)
        });
        let words = self.children.is_empty().then(|| {
            div()
                .flex_1()
                .min_w_0()
                .text_role(TextRole::Body)
                .child(self.name.clone())
        });
        let row = Checkbox::new(self.id)
            .checked(self.checked)
            .disabled(!self.enabled)
            .accessibility_label(self.name)
            .track_focus(&focus)
            .on_change(move |state, _, window, cx| {
                on_change(state == CheckboxState::Checked, window, cx);
            });
        let row = hover
            .track(row)
            .relative()
            .w_full()
            .rounded(metrics::RADIUS)
            .bg(ground)
            .child(
                div()
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || selector)
                    .flex()
                    .items_center()
                    .gap(metrics::FIELD_SPACE)
                    .w_full()
                    .min_h(metrics::CONTROL)
                    .px(metrics::FIELD_SPACE)
                    .py(px(8.))
                    .child(CheckBox::new(self.checked))
                    .children(words)
                    .children(self.children),
            )
            .children(ring);
        div()
            .flex_none()
            .w_full()
            .rounded(metrics::RADIUS)
            .when(below.is_some(), |this| this.bg(t.bg.field))
            .when(!self.enabled, |this| this.opacity(0.5))
            .child(row)
            .children(below)
    }
}
