//! Radio buttons that are easy to hit: a row with an explanation or a picture (07 §19.2). Put
//! the answers to one question into gpui-kit's `RadioGroup`, which gives them arrow keys and
//! one tab stop.

use std::rc::Rc;

use gpui_kit::base::Radio;
use gpui_kit::component::ThemeStyled as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, IntoElement, ParentElement as _, Pixels, RenderOnce,
    SharedString, Styled as _, Window, div, px,
};

use super::Action;
use crate::{TextRole, TextStyled as _, metrics, tokens};

/// The parts every radio button here shares: the name, the keys and the focus ring.
fn radio(
    id: ElementId,
    name: SharedString,
    checked: bool,
    on_choose: Action,
    window: &mut Window,
    cx: &mut App,
) -> Radio {
    let focus = window
        .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let show_focus = focus.is_focused(window) && window.last_input_was_keyboard();
    Radio::new(id)
        .track_focus(&focus)
        .checked(checked)
        .accessibility_label(name)
        .on_change(move |_, _, window, cx| on_choose(window, cx))
        .rounded(metrics::RADIUS)
        .when(show_focus, |this| this.focus_ring_style(window, cx))
}

/// The round mark of a radio button.
fn mark(checked: bool, cx: &App) -> Div {
    let t = tokens(cx);
    div().flex_none().size(px(20.)).rounded_full().map(|this| {
        if checked {
            this.border(px(6.))
                .border_color(t.accent.fill)
                .bg(t.text.on_accent)
        } else {
            this.border_1().border_color(t.line.control)
        }
    })
}

/// An answer in words, as wide as its parent. The chosen one stands in water.
#[derive(IntoElement)]
pub struct Choice {
    id: ElementId,
    title: SharedString,
    hint: SharedString,
    checked: bool,
    on_choose: Action,
}

impl Choice {
    /// `hint` is one plain sentence about what the answer does.
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        hint: impl Into<SharedString>,
        checked: bool,
        on_choose: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            hint: hint.into(),
            checked,
            on_choose: Rc::new(on_choose),
        }
    }
}

impl RenderOnce for Choice {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        radio(
            self.id,
            self.title.clone(),
            self.checked,
            self.on_choose,
            window,
            cx,
        )
        .flex()
        .gap(px(14.))
        .px(px(28.))
        .py(px(16.))
        .map(|this| {
            if self.checked {
                this.bg(t.water.back)
            } else {
                this
            }
        })
        .child(mark(self.checked, cx).mt(px(1.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_role(TextRole::BodyStrong)
                        .text_color(t.text.primary)
                        .child(self.title),
                )
                .child(
                    div()
                        .text_role(TextRole::Small)
                        .text_color(t.text.secondary)
                        .child(self.hint),
                ),
        )
    }
}

/// An answer to look at.
#[derive(IntoElement)]
pub struct PictureChoice {
    id: ElementId,
    title: SharedString,
    picture: AnyElement,
    checked: bool,
    on_choose: Action,
}

const PICTURE: (Pixels, Pixels) = (px(196.), px(112.));

impl PictureChoice {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        picture: impl IntoElement,
        checked: bool,
        on_choose: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            picture: picture.into_any_element(),
            checked,
            on_choose: Rc::new(on_choose),
        }
    }
}

impl RenderOnce for PictureChoice {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let frame = if self.checked {
            t.accent.fill
        } else {
            t.accent.fill.opacity(0.)
        };
        radio(
            self.id,
            self.title.clone(),
            self.checked,
            self.on_choose,
            window,
            cx,
        )
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            // The frame keeps its place when it is not drawn, so nothing jumps.
            div()
                .p(px(3.))
                .rounded(metrics::RADIUS + px(6.))
                .border(px(3.))
                .border_color(frame)
                .child(
                    div()
                        .w(PICTURE.0)
                        .h(PICTURE.1)
                        .overflow_hidden()
                        .rounded(metrics::RADIUS)
                        .child(self.picture),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(6.))
                .child(mark(self.checked, cx))
                .child(
                    div()
                        .text_role(TextRole::Body)
                        .text_color(t.text.primary)
                        .child(self.title),
                ),
        )
    }
}
