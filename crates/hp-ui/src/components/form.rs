//! Lines of a form (07 §3.9): a name on the left, its value on the right, and under them why
//! the value was refused. What can be changed lies on a ground of its own; what can only be
//! read does not.

use std::rc::Rc;

use gpui_kit::base::Button;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, BoxShadow, Context, Div, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement, Pixels, RenderOnce, SharedString,
    Styled as _, Window, div, point, px,
};

use super::Callback;
use super::feedback::{Hover, focus_of, focus_ring};
use super::icon_button::IconButton;
use crate::motion::shade;
use crate::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

#[derive(IntoElement)]
pub struct FormRow {
    name: SharedString,
    problem: Option<SharedString>,
    /// A name above the value: for a value that needs the whole width.
    stacked: bool,
    /// There is nothing to press in it, so it need not be as high as a button.
    low: bool,
    value: Vec<AnyElement>,
}

impl FormRow {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            problem: None,
            stacked: false,
            low: false,
            value: Vec::new(),
        }
    }

    /// A row to read.
    pub fn told(name: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        let row = Self {
            low: true,
            ..Self::new(name)
        };
        row.child(Value::new(value))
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
        let stacked = self.stacked;
        let height = if self.low { px(34.) } else { metrics::CONTROL };
        let name = div()
            .flex()
            .items_center()
            .text_role(TextRole::Body)
            .text_color(t.text.tertiary)
            .child(self.name);
        div()
            .flex_none()
            .map(|this| {
                if stacked {
                    this.child(name.pb(metrics::LINE_SPACE))
                        .children(self.value)
                } else {
                    this.child(
                        div()
                            .flex()
                            .child(
                                // Beside the first line of a tall value.
                                name.flex_none().w(metrics::FORM_NAME).h(height).pr(px(12.)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h(height)
                                    .items_center()
                                    .children(self.value),
                            ),
                    )
                }
            })
            .when_some(self.problem, |this, problem| {
                this.child(
                    div()
                        .pt(px(6.))
                        .when(!stacked, |this| this.pl(metrics::FORM_NAME))
                        .child(Problem::new(problem)),
                )
            })
    }
}

/// What is wrong with what was typed.
#[derive(Debug, IntoElement)]
pub struct Problem(SharedString);

impl Problem {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self(text.into())
    }
}

impl RenderOnce for Problem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .text_role(TextRole::Small)
            .text_color(tokens(cx).signal.fg)
            .child(self.0)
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
            .px(metrics::FIELD_SPACE)
            .text_role(TextRole::Body)
            .child(div().truncate().child(self.0))
    }
}

/// The place of a picture before the words of a value. It is the same for a flag, a logo and a
/// dot, so the words after them stand one below the other.
pub fn sign(picture: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_none()
        .w(metrics::SIGN)
        .justify_center()
        .child(picture)
}

/// A value that opens something to change it.
#[derive(IntoElement)]
pub struct FieldButton {
    id: ElementId,
    label: SharedString,
    picture: Option<AnyElement>,
    on_press: Callback,
}

impl FieldButton {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        on_press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            picture: None,
            on_press: Rc::new(on_press),
        }
    }

    /// Before the words.
    #[must_use]
    pub fn picture(mut self, picture: Option<AnyElement>) -> Self {
        self.picture = picture;
        self
    }
}

impl RenderOnce for FieldButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let hover = Hover::of(&self.id, window, cx);
        let focus = focus_of(&self.id, window, cx);
        let ring = focus_ring(&focus, metrics::RADIUS, window, cx);
        let ground = hover.choose([t.bg.field, t.bg.hover, t.bg.pressed], cx);
        let ground = shade(&self.id, "ground", ground, window, cx);
        let selector = self.id.to_string();
        let on_press = self.on_press;
        hover
            .track(Button::new(self.id).track_focus(&focus))
            .accessibility_label(self.label.clone())
            .on_click(move |_, window, cx| on_press(window, cx))
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .h(metrics::CONTROL)
            .items_center()
            .gap(px(10.))
            .px(metrics::FIELD_SPACE)
            .rounded(metrics::RADIUS)
            .bg(ground)
            .children(self.picture.map(sign))
            .child(
                div()
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || selector)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_role(TextRole::Body)
                    .child(self.label),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(t.text.tertiary)
                    .child(Glyph::new(Icon::Down, metrics::ICON_SMALL)),
            )
            .children(ring)
    }
}

/// The ground of a field, with a soft glow round it while the person types there.
fn field(focused: bool, cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .rounded(metrics::RADIUS)
        .bg(t.bg.field)
        .when(focused, |this| {
            this.shadow(vec![BoxShadow {
                color: t.accent.fill.opacity(0.22),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: metrics::GLOW,
                inset: false,
            }])
        })
}

/// Gets what is pasted before the field does. `true`: there is nothing left for the field.
type OnPaste = Rc<dyn Fn(&str, &mut Window, &mut App) -> bool>;

/// One line of text.
#[derive(IntoElement)]
pub struct TextField {
    state: Entity<InputState>,
    name: SharedString,
    heading: bool,
    eye: Option<[SharedString; 2]>,
    on_paste: Option<OnPaste>,
}

impl TextField {
    /// `name` is what a screen reader calls the field.
    pub fn new(state: &Entity<InputState>, name: impl Into<SharedString>) -> Self {
        Self {
            state: state.clone(),
            name: name.into(),
            heading: false,
            eye: None,
            on_paste: None,
        }
    }

    /// An eye at the end shows what is written, and hides it again: these are its two names.
    /// The state has to be masked by itself.
    #[must_use]
    pub fn secret(mut self, names: [SharedString; 2]) -> Self {
        self.eye = Some(names);
        self
    }

    #[must_use]
    pub fn on_paste(
        mut self,
        take: impl Fn(&str, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_paste = Some(Rc::new(take));
        self
    }

    /// The heading of a window that can be edited in its place.
    #[must_use]
    pub fn heading(mut self) -> Self {
        self.heading = true;
        self
    }
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = self.state.focus_handle(cx).is_focused(window);
        let eye = self.eye.map(|[show, hide]| {
            let state = self.state.clone();
            let is_masked = state.read(cx).presentation().is_masked();
            let (icon, name) = if is_masked {
                (Icon::Eye, show)
            } else {
                (Icon::EyeClosed, hide)
            };
            let id = ("eye", state.entity_id());
            let press = move |window: &mut Window, cx: &mut App| {
                state.update(cx, |state, cx| state.set_masked(!is_masked, window, cx));
            };
            let eye = IconButton::new(id, icon, name, press).small().last();
            // As far from the end of the field as from its top and bottom.
            div()
                .pr((metrics::CONTROL - metrics::CONTROL_SMALL) / 2.)
                .child(eye)
        });
        field(focused, cx)
            .h(metrics::CONTROL)
            .items_center()
            .child(
                Input::new(&self.state)
                    .large()
                    .appearance(false)
                    .px(metrics::FIELD_SPACE)
                    .aria_label(self.name)
                    .when_some(self.on_paste, |this, take| {
                        this.on_paste(move |item, window, cx| {
                            item.text().is_some_and(|text| take(&text, window, cx))
                        })
                    })
                    .text_role(if self.heading {
                        TextRole::Panel
                    } else {
                        TextRole::Body
                    }),
            )
            .children(eye)
    }
}

/// What gpui-kit leaves round several lines of text by itself.
const KIT_SIDE: Pixels = px(10.);
const KIT_TOP: Pixels = px(8.);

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

    /// The text of a field that is `least` lines high and grows up to `most` of them.
    pub fn state(
        least: usize,
        most: usize,
        window: &mut Window,
        cx: &mut Context<TextareaState>,
    ) -> TextareaState {
        TextareaState::new(window, cx)
            .auto_grow(least, most)
            // What is longer stops at its ends. On a Mac the kit would pull it past them.
            .scroll_bounce(false)
    }
}

impl RenderOnce for TextArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = self.state.focus_handle(cx).is_focused(window);
        field(focused, cx)
            .px(metrics::FIELD_SPACE - KIT_SIDE)
            .py(metrics::FIELD_TOP - KIT_TOP)
            .child(
                Textarea::new(&self.state)
                    .appearance(false)
                    .aria_label(self.name)
                    .text_role(TextRole::Body),
            )
    }
}
