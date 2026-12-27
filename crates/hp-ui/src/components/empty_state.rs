//! A page with nothing on it yet: a few sleeping beasts that open their eyes under the
//! pointer, one line and one thing to do (07 §2.3).

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, Styled as _, Window, div, px,
};

use super::Callback;
use super::action::{Action, ActionLook};
use super::feedback::Hover;
use crate::motion::arrive;
use crate::{Icon, Picture, Portrait, TextRole, TextStyled as _, metrics, tokens};

/// Fills the rest of the page.
#[derive(IntoElement)]
pub struct EmptyState {
    title: SharedString,
    hint: SharedString,
    action: Option<(SharedString, Icon, Callback)>,
    is_busy: bool,
}

const BEASTS: usize = 3;

impl EmptyState {
    pub fn new(title: impl Into<SharedString>, hint: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            hint: hint.into(),
            action: None,
            is_busy: false,
        }
    }

    /// The one thing to do here.
    #[must_use]
    pub fn action(
        mut self,
        icon: Icon,
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some((label.into(), icon, Rc::new(run)));
        self
    }

    /// See [`Action::busy`].
    #[must_use]
    pub fn busy(mut self, is_busy: bool) -> Self {
        self.is_busy = is_busy;
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let beasts: Vec<_> = (0..BEASTS)
            .map(|ix| {
                let id = ElementId::NamedInteger("sleeping-beast".into(), ix as u64);
                let hover = Hover::of(&id, window, cx);
                let beast = Picture::from_id(&format!("empty-{ix}"));
                let beast = Portrait::new(beast, metrics::PICTURE_LARGE).awake(hover.is_on(cx));
                hover.track(div().id(id).flex_none().child(beast))
            })
            .collect();
        let content = div()
            .flex()
            .flex_col()
            .items_center()
            .max_w(px(520.))
            .child(div().flex().gap(px(14.)).children(beasts))
            .child(
                div()
                    .mt(px(28.))
                    .text_role(TextRole::Title)
                    .text_color(t.text.primary)
                    .text_center()
                    .child(self.title),
            )
            .when(!self.hint.is_empty(), |this| {
                this.child(
                    div()
                        .mt(px(10.))
                        .text_role(TextRole::Body)
                        .text_color(t.text.tertiary)
                        .text_center()
                        .child(self.hint),
                )
            })
            .children(self.action.map(|(label, icon, run)| {
                let press = move |window: &mut Window, cx: &mut App| run(window, cx);
                let action = Action::new("empty-action", label, ActionLook::Main, press);
                div()
                    .flex()
                    .mt(px(26.))
                    .child(action.icon(icon).busy(self.is_busy))
            }));
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .p(px(30.))
            .rounded(metrics::RADIUS_ISLAND)
            .bg(t.bg.island)
            .child(arrive(content, "empty-state", window, cx))
    }
}
