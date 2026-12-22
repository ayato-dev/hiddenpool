//! Answers side by side, all in sight: a few words, or a picture above them (07 §8.1).

use std::rc::Rc;

use gpui_kit::base::{Radio, RadioGroup};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Axis, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::Callback;
use super::feedback::{Hover, focus_frame, focus_of};
use crate::{TextRole, TextStyled as _, metrics, tokens};

/// One answer.
pub struct Choice {
    label: SharedString,
    picture: Option<AnyElement>,
    chosen: bool,
    on_choose: Callback,
}

impl Choice {
    pub fn new(
        label: impl Into<SharedString>,
        chosen: bool,
        on_choose: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            picture: None,
            chosen,
            on_choose: Rc::new(on_choose),
        }
    }

    #[must_use]
    pub fn picture(mut self, picture: impl IntoElement) -> Self {
        self.picture = Some(picture.into_any_element());
        self
    }

    fn render(self, id: ElementId, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let hover = Hover::of(&id, window, cx);
        let focus = focus_of(&id, window, cx);
        let frame = focus_frame(&focus, window, cx);
        let chosen = self.chosen;
        let on_choose = self.on_choose;
        let selector = id.to_string();
        let words = div()
            // How a test finds what to press; nothing outside the tests.
            .debug_selector(move || selector)
            .flex()
            .flex_1()
            .items_center()
            .justify_between()
            .gap(px(14.))
            .px(metrics::CELL_SMALL)
            .whitespace_nowrap()
            .map(|this| {
                if chosen {
                    this.bg(t.bg.inverse)
                        .text_role(TextRole::BodyStrong)
                        .text_color(t.text.on_inverse)
                } else {
                    this.text_role(TextRole::Body)
                        .text_color(t.text.primary)
                        .when(hover.is_on(cx), |this| this.bg(t.bg.hover))
                }
            })
            .child(self.label.clone())
            // The mark keeps its place, so the words do not move when the answer changes.
            .child(
                div()
                    .flex_none()
                    .size(px(12.))
                    .when(chosen, |this| this.bg(t.accent.fill)),
            );
        let radio = Radio::new(id)
            .checked(chosen)
            .accessibility_label(self.label)
            .track_focus(&focus)
            .on_change(move |_, _, window, cx| on_choose(window, cx))
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .border_l_1()
            .border_color(t.line.cell)
            .when_some(self.picture, |this, picture| {
                this.min_w_0().child(
                    div()
                        .h(px(104.))
                        .overflow_hidden()
                        .border_b_1()
                        .border_color(t.line.cell)
                        .child(picture),
                )
            })
            .child(words)
            .children(frame);
        hover.track(radio)
    }
}

/// The answers to one question. Arrow keys walk them, `Tab` stops once.
#[derive(IntoElement)]
pub struct Choices {
    id: SharedString,
    name: SharedString,
    answers: Vec<Choice>,
    wide: bool,
}

impl Choices {
    /// `name` is what a screen reader calls the question.
    pub fn new(
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        answers: impl IntoIterator<Item = Choice>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            answers: answers.into_iter().collect(),
            wide: false,
        }
    }

    /// Shares the whole width of the row between the answers.
    #[must_use]
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }
}

impl RenderOnce for Choices {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id;
        let answers: Vec<AnyElement> = self
            .answers
            .into_iter()
            .enumerate()
            .map(|(ix, choice)| {
                let id = ElementId::NamedInteger(id.clone(), ix as u64);
                choice.render(id, window, cx).into_any_element()
            })
            .collect();
        RadioGroup::new((ElementId::from(id), "group"))
            .axis(Axis::Horizontal)
            .aria_label(self.name)
            .flex()
            .when(self.wide, |this| this.flex_1().min_w_0())
            .children(answers)
    }
}
