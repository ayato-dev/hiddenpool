//! Lines of a form in a side panel (07 §3.9): a name on the left, its value on the right, and
//! under them why the value was refused.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement, RenderOnce, SharedString, Styled as _,
    Window, div, px,
};

use crate::{TextRole, TextStyled as _, metrics, tokens};

#[derive(IntoElement)]
pub struct FormRow {
    name: SharedString,
    problem: Option<SharedString>,
    /// A name above the value: for a value that needs the whole width.
    stacked: bool,
    value: Vec<AnyElement>,
}

impl FormRow {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            problem: None,
            stacked: false,
            value: Vec::new(),
        }
    }

    #[must_use]
    pub fn problem(mut self, problem: Option<SharedString>) -> Self {
        self.problem = problem;
        self
    }

    #[must_use]
    pub fn stacked(mut self) -> Self {
        self.stacked = true;
        self
    }
}

impl ParentElement for FormRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.value.extend(elements);
    }
}

impl RenderOnce for FormRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let name = div()
            .flex()
            .flex_none()
            .items_center()
            .pl(metrics::CELL)
            .text_role(TextRole::Body)
            .text_color(t.text.tertiary)
            .child(self.name);
        div()
            .border_b_1()
            .border_color(t.line.cell)
            .map(|this| {
                if self.stacked {
                    this.child(name.pt(px(14.)))
                        .child(div().px(px(12.)).pb(px(8.)).children(self.value))
                } else {
                    this.child(
                        div()
                            .flex()
                            .h(metrics::FORM_ROW)
                            .child(name.w(metrics::FORM_NAME))
                            .child(div().flex().flex_1().min_w_0().children(self.value)),
                    )
                }
            })
            .when_some(self.problem, |this, problem| {
                this.child(
                    div()
                        .px(metrics::CELL)
                        .pb(px(12.))
                        .text_role(TextRole::Small)
                        .text_color(t.signal.fg)
                        .child(problem),
                )
            })
    }
}

/// A value to read in a [`FormRow`].
#[derive(Debug, IntoElement)]
pub struct Value(SharedString);

impl Value {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self(text.into())
    }
}

impl RenderOnce for Value {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .px(px(12.))
            .text_role(TextRole::Body)
            .child(div().truncate().child(self.0))
    }
}

/// One line of text. Fills the height of its parent.
#[derive(Debug, IntoElement)]
pub struct TextField {
    state: Entity<InputState>,
    name: SharedString,
    role: TextRole,
}

impl TextField {
    /// `name` is what a screen reader calls the field.
    pub fn new(state: &Entity<InputState>, name: impl Into<SharedString>) -> Self {
        Self {
            state: state.clone(),
            name: name.into(),
            role: TextRole::Body,
        }
    }

    /// The heading of a panel that can be edited in its place.
    #[must_use]
    pub fn heading(mut self) -> Self {
        self.role = TextRole::Panel;
        self
    }
}

impl RenderOnce for TextField {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .child(
                Input::new(&self.state)
                    .large()
                    .appearance(false)
                    .aria_label(self.name)
                    .text_role(self.role),
            )
    }
}

/// Several lines of text; grows with them.
#[derive(Debug, IntoElement)]
pub struct TextArea {
    state: Entity<TextareaState>,
    name: SharedString,
}

impl TextArea {
    pub fn new(state: &Entity<TextareaState>, name: impl Into<SharedString>) -> Self {
        Self {
            state: state.clone(),
            name: name.into(),
        }
    }
}

impl RenderOnce for TextArea {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        Textarea::new(&self.state)
            .appearance(false)
            .aria_label(self.name)
            .text_role(TextRole::Body)
    }
}
