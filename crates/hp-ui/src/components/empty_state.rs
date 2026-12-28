//! A page with nothing on it yet: a few sleeping beasts that open their eyes under the
//! pointer, one line and one thing to do (07 §2.3).

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, Styled as _, Window, div, px,
};

use super::action::{Action, ActionLook};
use super::feedback::Hover;
use super::{Callback, spoken};
use crate::motion::arrive;
use crate::{Icon, Picture, Portrait, TextRole, TextStyled as _, metrics, tokens};

/// Fills the rest of the page.
#[derive(IntoElement)]
pub struct EmptyState {
    title: SharedString,
    hint: SharedString,
    action: Option<Deed>,
    other: Option<Deed>,
    is_busy: bool,
}

/// What can be done here.
type Deed = (SharedString, Icon, Callback);

const BEASTS: usize = 3;

impl EmptyState {
    pub fn new(title: impl Into<SharedString>, hint: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            hint: hint.into(),
            action: None,
            other: None,
            is_busy: false,
        }
    }

    /// The main thing to do here.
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

    /// Another way to begin, beside the main one.
    #[must_use]
    pub fn or(
        mut self,
        icon: Icon,
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.other = Some((label.into(), icon, Rc::new(run)));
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
        let button = |id: &'static str, look, (label, icon, run): Deed| {
            let press = move |window: &mut Window, cx: &mut App| run(window, cx);
            Action::new(id, label, look, press).icon(icon)
        };
        let other = self.other;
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
                    .child(spoken(self.title)),
            )
            .when(!self.hint.is_empty(), |this| {
                this.child(
                    div()
                        .mt(px(10.))
                        .text_role(TextRole::Body)
                        .text_color(t.text.tertiary)
                        .text_center()
                        .child(spoken(self.hint)),
                )
            })
            .children(self.action.map(|main| {
                let main = button("empty-action", ActionLook::Main, main);
                let other = other.map(|other| button("empty-other", ActionLook::Quiet, other));
                div()
                    .flex()
                    .gap(metrics::GAP)
                    .mt(px(26.))
                    .children(other)
                    .child(main.busy(self.is_busy))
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
