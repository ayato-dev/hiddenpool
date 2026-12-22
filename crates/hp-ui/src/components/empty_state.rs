//! A page with nothing on it yet: one big line, one action, and a row of sleeping beasts that
//! open their eyes under the pointer (07 §2.3).

use std::rc::Rc;

use gpui_kit::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, Styled as _, Window, div, px,
};

use super::Callback;
use super::action::{Action, ActionLook};
use super::feedback::Hover;
use crate::{Beast, BeastPicture, TextRole, TextStyled as _, metrics, tokens};

/// Fills the rest of the page.
#[derive(IntoElement)]
pub struct EmptyState {
    title: SharedString,
    hint: SharedString,
    action: Option<(SharedString, Callback)>,
}

/// Enough beasts to fill the widest screen; those that do not fit are cut off.
const BEASTS: usize = 40;

impl EmptyState {
    pub fn new(title: impl Into<SharedString>, hint: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            hint: hint.into(),
            action: None,
        }
    }

    /// The one thing to do here.
    #[must_use]
    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Rc::new(run)));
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
                let beast = Beast::from_id(&format!("empty-{ix}"));
                let picture = BeastPicture::new(beast, metrics::BEAST_LARGE, hover.is_on(cx));
                hover.track(div().id(id).flex_none().child(picture))
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(px(60.))
                    .pt(px(84.))
                    .child(
                        div()
                            .max_w(px(820.))
                            .text_role(TextRole::Display)
                            .text_color(t.text.primary)
                            .child(self.title),
                    )
                    .child(
                        div()
                            .mt(px(18.))
                            .text_role(TextRole::Body)
                            .text_color(t.text.secondary)
                            .child(self.hint),
                    )
                    .children(self.action.map(|(label, run)| {
                        div()
                            .flex()
                            .mt(px(28.))
                            .h(metrics::PAGE_BAR)
                            .child(Action::new(
                                "empty-action",
                                label,
                                ActionLook::Main,
                                move |window, cx| run(window, cx),
                            ))
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(26.))
                    .pl(px(24.))
                    .pb(px(6.))
                    .overflow_hidden()
                    .children(beasts),
            )
    }
}
