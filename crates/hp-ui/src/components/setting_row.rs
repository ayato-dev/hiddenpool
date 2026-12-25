//! One setting: its sign, its name and the control (07 §8.1).

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, SharedString, Styled as _, Window,
    div, px, relative,
};

use super::tile::Tile;
use crate::{Icon, TextRole, TextStyled as _, Tone, metrics, tokens};

/// The second line of a setting. Most settings have none: their name says it all.
#[derive(Debug, Clone)]
pub enum Note {
    /// What cannot be guessed from the name.
    Plain(SharedString),
    /// A value to read, such as a path or a version.
    Data(SharedString),
    /// The setting does not work as asked, and why.
    Problem(SharedString),
}

#[derive(IntoElement)]
pub struct SettingRow {
    sign: AnyElement,
    title: SharedString,
    note: Option<Note>,
    /// How far something that takes time is, from 0 to 1.
    progress: Option<f32>,
    control: Vec<AnyElement>,
}

impl SettingRow {
    pub fn new(icon: Icon, tone: Tone, title: impl Into<SharedString>) -> Self {
        Self::with_sign(Tile::new(icon, tone), title)
    }

    /// With a picture of its own in the place of the tile.
    pub fn with_sign(sign: impl IntoElement, title: impl Into<SharedString>) -> Self {
        Self {
            sign: sign.into_any_element(),
            title: title.into(),
            note: None,
            progress: None,
            control: Vec::new(),
        }
    }

    #[must_use]
    pub fn note(mut self, note: Option<Note>) -> Self {
        self.note = note;
        self
    }

    #[must_use]
    pub fn progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress;
        self
    }
}

/// Children are the control on the right.
impl ParentElement for SettingRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.control.extend(elements);
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let note = self.note.map(|note| match note {
            Note::Plain(text) => (text, t.text.tertiary, TextRole::Small),
            Note::Data(text) => (text, t.text.secondary, TextRole::Mono),
            Note::Problem(text) => (text, t.signal.fg, TextRole::Small),
        });
        div()
            .flex()
            .flex_none()
            .min_h(metrics::ROW)
            .items_center()
            .gap(px(16.))
            .px(metrics::FIELD_SPACE)
            .py(px(12.))
            .text_color(t.text.primary)
            .child(self.sign)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_role(TextRole::Name).child(self.title))
                    .when_some(note, |this, (text, color, role)| {
                        this.child(
                            div()
                                .mt(px(2.))
                                .text_role(role)
                                .text_color(color)
                                .child(text),
                        )
                    })
                    .children(self.progress.map(|progress| {
                        div()
                            .mt(px(10.))
                            .h(metrics::PROGRESS)
                            .rounded(metrics::PROGRESS / 2.)
                            .bg(t.bg.hover)
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(progress))
                                    .rounded(metrics::PROGRESS / 2.)
                                    .bg(t.accent.fill),
                            )
                    })),
            )
            .when(!self.control.is_empty(), |this| {
                this.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(metrics::GAP)
                        .children(self.control),
                )
            })
    }
}
