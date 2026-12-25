//! Answers side by side, all in sight: a few words, or a picture above them (07 §8.1).

use std::rc::Rc;

use gpui_kit::base::{Radio, RadioGroup};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Axis, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::Callback;
use super::feedback::{Hover, focus_of, focus_ring};
use super::slide::Slide;
use crate::motion::shade;
use crate::{TextRole, TextStyled as _, metrics, tokens};

/// One answer.
pub struct Choice {
    label: SharedString,
    note: Option<SharedString>,
    picture: Option<AnyElement>,
    small: bool,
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
            note: None,
            picture: None,
            small: false,
            chosen,
            on_choose: Rc::new(on_choose),
        }
    }

    /// Makes a card of the answer. All answers of a question have a picture or none has.
    #[must_use]
    pub fn picture(mut self, picture: impl IntoElement) -> Self {
        self.picture = Some(picture.into_any_element());
        self
    }

    /// A card for a row of many, with its words in the middle.
    #[must_use]
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// A few more words on the card, under the answer.
    #[must_use]
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }

    fn render(self, id: ElementId, row: Row, window: &mut Window, cx: &mut App) -> Radio {
        let t = tokens(cx);
        let hover = Hover::of(&id, window, cx);
        let focus = focus_of(&id, window, cx);
        let (chosen, lit) = (self.chosen, hover.is_on(cx));
        let is_card = self.picture.is_some();
        let radius = if is_card {
            metrics::RADIUS_ROW
        } else {
            metrics::RADIUS_SMALL
        };
        let ring = focus_ring(&focus, radius, window, cx);
        let ground = if is_card {
            let ground = hover.choose([t.bg.field, t.bg.hover, t.bg.pressed], cx);
            shade(&id, "ground", ground, window, cx)
        } else if chosen {
            t.bg.chosen.opacity(if row.has_mark { 0. } else { 1. })
        } else {
            // A shadow of the ground the answer would get.
            let grounds = [0., 0.4, 0.7].map(|share| t.bg.chosen.opacity(share));
            shade(&id, "ground", hover.choose(grounds, cx), window, cx)
        };
        // The frame of the chosen card grows out of the card itself.
        let frame = t.accent.fill.opacity(if chosen { 1. } else { 0. });
        let frame = shade(&id, "frame", frame, window, cx);
        let on_choose = self.on_choose;
        let selector = id.to_string();
        let ink = if chosen || lit || is_card {
            t.text.primary
        } else {
            t.text.tertiary
        };
        let ink = shade(&id, "ink", ink, window, cx);
        let words = div()
            // How a test finds what to press; nothing outside the tests.
            .debug_selector(move || selector)
            .text_role(TextRole::Body)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ink)
            .whitespace_nowrap()
            .child(self.label.clone());
        let radio = Radio::new(id)
            .checked(chosen)
            .accessibility_label(self.label)
            .track_focus(&focus)
            .on_change(move |_, _, window, cx| on_choose(window, cx))
            .relative()
            .flex()
            .flex_1()
            .rounded(radius)
            .bg(ground);
        let radio = match self.picture {
            Some(picture) => radio
                .min_w_0()
                .flex_col()
                .map(|this| {
                    if self.small {
                        this.items_center().gap(px(8.)).px(px(6.)).py(px(14.))
                    } else {
                        this.gap(px(12.)).p(px(16.))
                    }
                })
                .child(picture)
                .child(div().child(words).children(self.note.map(|note| {
                    div()
                        .text_role(TextRole::Small)
                        .text_color(t.text.tertiary)
                        .child(note)
                })))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(radius)
                        .border(px(3.))
                        .border_color(frame),
                ),
            None => radio
                .h_full()
                .items_center()
                .justify_center()
                .px(row.side)
                .child(words),
        };
        hover.track(radio.children(ring))
    }
}

/// What an answer has to know of the row it stands in.
#[derive(Clone, Copy)]
struct Row {
    /// The ground of the chosen answer lies under all of them already.
    has_mark: bool,
    /// Room on both sides of the words.
    side: Pixels,
}

/// The answers to one question. Arrow keys walk them, `Tab` stops once.
#[derive(IntoElement)]
pub struct Choices {
    id: SharedString,
    name: SharedString,
    answers: Vec<Choice>,
    wide: bool,
    tight: bool,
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
            tight: false,
        }
    }

    /// Less room round the words: for many answers in one row.
    #[must_use]
    pub fn tight(mut self) -> Self {
        self.tight = true;
        self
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
        let cards = self.answers.iter().any(|answer| answer.picture.is_some());
        let slide = Slide::of(&ElementId::from(id.clone()), window, cx);
        let chosen = self.answers.iter().position(|answer| answer.chosen);
        let mark = slide.mark(chosen.filter(|_| !cards), metrics::TRACK_SPACE, window, cx);
        let mark = mark.map(|mark| mark.rounded(metrics::RADIUS_SMALL).bg(tokens(cx).bg.chosen));
        let row = Row {
            has_mark: mark.is_some(),
            side: if self.tight { px(6.) } else { px(16.) },
        };
        let answers: Vec<AnyElement> = self
            .answers
            .into_iter()
            .enumerate()
            .map(|(ix, choice)| {
                let id = ElementId::NamedInteger(id.clone(), ix as u64);
                let answer = choice.render(id, row, window, cx);
                if cards {
                    return answer.into_any_element();
                }
                answer.child(slide.spot(ix)).into_any_element()
            })
            .collect();
        RadioGroup::new((ElementId::from(id), "group"))
            .axis(Axis::Horizontal)
            .aria_label(self.name)
            .flex()
            .map(|this| {
                if cards {
                    this.gap(metrics::GAP)
                } else {
                    this.h(metrics::CONTROL)
                        .p(metrics::TRACK_SPACE)
                        .gap(px(3.))
                        .rounded(metrics::RADIUS)
                        .bg(tokens(cx).bg.hover)
                }
            })
            .when(self.wide, |this| this.flex_1().min_w_0())
            .relative()
            .children(mark)
            .children(answers)
    }
}
