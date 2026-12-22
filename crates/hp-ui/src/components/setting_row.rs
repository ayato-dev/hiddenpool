//! One setting: a row from edge to edge with an icon, a name and the control (07 §8.1).

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, SharedString, Styled as _, Window,
    div, px, relative,
};

use crate::{Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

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
    icon: Icon,
    title: SharedString,
    note: Option<Note>,
    /// How far something that takes time is, from 0 to 1.
    progress: Option<f32>,
    control: Vec<AnyElement>,
}

impl SettingRow {
    pub fn new(icon: Icon, title: impl Into<SharedString>) -> Self {
        Self {
            icon,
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

/// Children are the control on the right. They stretch to the height of the row.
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
            .relative()
            .flex()
            .min_h(metrics::ROW)
            .border_b_1()
            .border_color(t.line.cell)
            .text_color(t.text.primary)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(18.))
                    .px(metrics::CELL)
                    .py(px(10.))
                    .child(PixelIcon::new(self.icon, metrics::ICON))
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
                            }),
                    ),
            )
            .children(self.control)
            .children(self.progress.map(|progress| {
                div()
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .h(metrics::PROGRESS)
                    .w(relative(progress))
                    .bg(t.accent.fill)
            }))
    }
}
