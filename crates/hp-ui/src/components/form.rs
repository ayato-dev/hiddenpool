//! Lines of a form (07 §3.9): a name and its value on one ground, so that the eye does not have
//! to find which belongs to which. Lines about the same thing stand close together as one group.

use std::rc::Rc;

use gpui_kit::base::Button;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, Focusable, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, RenderOnce, SharedString, Styled, Text,
    Window, div, px,
};

use super::feedback::{Hover, focus_of, focus_ring, glow};
use super::icon_button::IconButton;
use super::{Callback, named, spoken};
use crate::motion::shade;
use crate::{Glyph, Icon, TextRole, TextStyled, metrics, tokens};

/// Which corners of a line are those of its group.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Edge {
    #[default]
    Alone,
    First,
    Middle,
    Last,
}

impl Edge {
    fn of(ix: usize, count: usize) -> Self {
        match (ix == 0, ix + 1 == count) {
            (true, true) => Self::Alone,
            (true, false) => Self::First,
            (false, false) => Self::Middle,
            (false, true) => Self::Last,
        }
    }

    pub(super) fn round<E: Styled>(self, element: E) -> E {
        let (outer, joint) = (metrics::RADIUS, metrics::RADIUS_JOINT);
        let (top, bottom) = match self {
            Self::Alone => (outer, outer),
            Self::First => (outer, joint),
            Self::Middle => (joint, joint),
            Self::Last => (joint, outer),
        };
        element.rounded_t(top).rounded_b(bottom)
    }
}

/// What a line gives the value that fills it: the name before it and what stands after it.
#[derive(Default)]
pub struct Place {
    name: Option<SharedString>,
    pub(super) edge: Edge,
    /// What is wrong with the value.
    problem: Option<SharedString>,
    /// The name stands over the value.
    is_above: bool,
    /// The value is only read, and so is its name.
    is_told: bool,
    /// Nothing in the group can be pressed, so its lines need not be as high as buttons.
    is_low: bool,
    end: Option<AnyElement>,
}

impl Place {
    /// The name, as wide as in every other line.
    pub(super) fn name(&self, cx: &App) -> Option<Div> {
        let name = self.name.clone()?;
        let words = div()
            .flex_none()
            .text_role(TextRole::Body)
            .text_color(tokens(cx).text.tertiary);
        // What can be pressed or written in tells its name by itself.
        let words = if self.is_told {
            words.child(Text::new("name".into(), name))
        } else {
            words.child(name)
        };
        Some(if self.is_above {
            words
        } else {
            words.w(metrics::FORM_NAME - metrics::FIELD_SPACE)
        })
    }

    /// What a screen reader calls the thing in the line. It hears no more of a field than its name
    /// when the keyboard comes there, so what is wrong with the value belongs to the name.
    pub(super) fn called(&self, name: SharedString) -> SharedString {
        match &self.problem {
            Some(problem) => format!("{name}. {problem}").into(),
            None => name,
        }
    }

    /// The same for a thing that shows its value and does not tell it.
    pub(super) fn called_with(&self, value: &str) -> SharedString {
        self.called(match &self.name {
            Some(name) => named(name, value),
            None => value.to_owned().into(),
        })
    }

    /// What stands after the value, as far from the end of the line as from its top. `space` is
    /// what the line itself leaves at its end.
    pub(super) fn end(&mut self, space: Pixels) -> Option<Div> {
        let end = self.end.take()?;
        let end = div().flex().flex_none().items_center().child(end);
        Some(end.mr(END_SPACE - space))
    }

    pub(super) fn height(&self) -> Pixels {
        if self.is_low {
            metrics::CONTROL_SMALL
        } else {
            metrics::CONTROL
        }
    }

    pub(super) fn has_name(&self) -> bool {
        self.name.is_some()
    }

    /// Where the words of the value begin.
    pub(super) fn indent(&self) -> Pixels {
        if self.has_name() {
            metrics::FORM_NAME
        } else {
            metrics::FIELD_SPACE
        }
    }
}

/// Between a small button and the edges of the line it stands in.
pub(super) const END_SPACE: Pixels = px((48. - 40.) / 2.);

/// What can stand in a line of a form. It fills the line, so all of the line can be pressed.
pub trait Field {
    fn placed(self, place: Place) -> AnyElement;
}

/// The way from a place to the value in it.
type Fill = Box<dyn FnOnce(Place) -> AnyElement>;

#[derive(IntoElement)]
pub struct FormRow {
    place: Place,
    is_told: bool,
    fill: Fill,
}

impl FormRow {
    pub fn new(name: impl Into<SharedString>, field: impl Field + 'static) -> Self {
        let mut row = Self::nameless(field);
        row.place.name = Some(name.into());
        row
    }

    fn nameless(field: impl Field + 'static) -> Self {
        Self {
            place: Place::default(),
            is_told: false,
            fill: Box::new(|place| field.placed(place)),
        }
    }

    /// A line to read.
    pub fn told(name: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self {
            is_told: true,
            ..Self::new(name, Value::new(value))
        }
    }

    /// See [`Value::whole`].
    pub fn told_whole(name: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self {
            is_told: true,
            ..Self::new(name, Value::whole(value))
        }
    }

    /// The same without a name: the value says everything by itself.
    pub fn said(value: impl Into<SharedString>) -> Self {
        Self {
            is_told: true,
            ..Self::nameless(Value::whole(value))
        }
    }

    #[must_use]
    pub fn problem(mut self, problem: Option<SharedString>) -> Self {
        self.place.problem = problem;
        self
    }

    /// The name above the value: for a value that needs the whole width.
    #[must_use]
    pub fn stacked(mut self) -> Self {
        self.place.is_above = true;
        self
    }

    /// Something small after the value.
    #[must_use]
    pub fn end(mut self, end: impl IntoElement) -> Self {
        self.place.end = Some(end.into_any_element());
        self
    }
}

impl RenderOnce for FormRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let indent = if self.place.is_above {
            metrics::FIELD_SPACE
        } else {
            self.place.indent()
        };
        // Two lines may tell the same, each of its own.
        let id = self.place.name.clone().unwrap_or_default();
        let problem = self.place.problem.clone();
        div()
            .id(id)
            .flex()
            .flex_none()
            .flex_col()
            .child((self.fill)(self.place))
            .when_some(problem, |this, problem| {
                let problem = Problem::new(problem);
                this.child(div().pl(indent).py(px(6.)).child(problem))
            })
    }
}

/// The heading of things that belong together, one of several in a window.
pub fn heading(title: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .pt(metrics::SECTION_SPACE - metrics::PART_SPACE)
        .pb(metrics::LINE_SPACE)
        .text_role(TextRole::BodyStrong)
        .text_color(tokens(cx).text.secondary)
        .child(spoken(title))
}

/// Lines about the same thing.
#[derive(IntoElement)]
pub struct FormGroup {
    title: Option<SharedString>,
    rows: Vec<FormRow>,
}

impl FormGroup {
    pub fn new(rows: impl IntoIterator<Item = FormRow>) -> Self {
        Self {
            title: None,
            rows: rows.into_iter().collect(),
        }
    }

    /// `None` without any lines: a group of nothing would still keep its neighbours apart.
    pub fn some(rows: impl IntoIterator<Item = FormRow>) -> Option<Self> {
        Some(Self::new(rows)).filter(|group| !group.rows.is_empty())
    }

    #[must_use]
    pub fn titled(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }
}

impl RenderOnce for FormGroup {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let count = self.rows.len();
        let is_low = self
            .rows
            .iter()
            .all(|row| row.is_told && row.place.end.is_none());
        let rows = self.rows.into_iter().enumerate().map(|(ix, mut row)| {
            row.place.edge = Edge::of(ix, count);
            row.place.is_low = is_low;
            row
        });
        let title = self.title.map(|title| heading(title, cx));
        div()
            .flex()
            .flex_none()
            .flex_col()
            .children(title)
            .child(div().flex().flex_col().gap(metrics::GLOW).children(rows))
    }
}

/// A line on the ground of a field, with something in it that has no ground of its own.
#[derive(IntoElement)]
pub(super) struct Ground {
    place: Place,
    content: AnyElement,
    is_split: bool,
}

impl Ground {
    pub(super) fn new(place: Place, content: impl IntoElement) -> Self {
        Self {
            place,
            content: content.into_any_element(),
            is_split: false,
        }
    }

    /// The name takes all the room, and the content, which is small, stands at the end.
    pub(super) fn split(mut self) -> Self {
        self.is_split = true;
        self
    }
}

impl RenderOnce for Ground {
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let end = self.place.end(metrics::FIELD_SPACE);
        let name = self.place.name(cx);
        let (name, content) = if self.is_split {
            let name = name.map(|name| name.flex_1().min_w_0().truncate());
            (name, div().flex_none())
        } else {
            (name, div().flex().flex_1().min_w_0())
        };
        self.place
            .edge
            .round(div())
            .flex()
            .flex_none()
            .w_full()
            .min_h(self.place.height())
            .items_center()
            .px(metrics::FIELD_SPACE)
            .bg(tokens(cx).bg.field)
            .children(name)
            .child(content.child(self.content))
            .children(end)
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
            .child(spoken(self.0))
    }
}

/// A value to read in a [`FormRow`].
pub struct Value(AnyElement);

impl Value {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self::of(div().truncate().child(spoken(text)))
    }

    /// A long one goes on in the next line: what would be cut off may be what matters.
    pub fn whole(text: impl Into<SharedString>) -> Self {
        Self::of(div().py(px(8.)).child(text.into()))
    }

    /// Something else than words alone.
    pub fn of(content: impl IntoElement) -> Self {
        Self(content.into_any_element())
    }
}

impl Field for Value {
    fn placed(self, mut place: Place) -> AnyElement {
        place.is_told = true;
        let content = div().flex_1().min_w_0().text_role(TextRole::Body);
        Ground::new(place, content.child(self.0)).into_any_element()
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
    place: Place,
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
            place: Place::default(),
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

impl Field for FieldButton {
    fn placed(mut self, place: Place) -> AnyElement {
        self.place = place;
        self.into_any_element()
    }
}

impl RenderOnce for FieldButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let mut place = self.place;
        let hover = Hover::of(&self.id, window, cx);
        let focus = focus_of(&self.id, window, cx);
        let ring = focus_ring(&focus, metrics::RADIUS, window, cx);
        let ring = ring.map(|ring| place.edge.round(ring));
        let ground = hover.choose([t.bg.field, t.bg.hover, t.bg.pressed], cx);
        let ground = shade(&self.id, "ground", ground, window, cx);
        let selector = self.id.to_string();
        let on_press = self.on_press;
        let button = hover.track(Button::new(self.id).track_focus(&focus));
        let end = place.end(metrics::FIELD_SPACE);
        let called = place.called_with(&self.label);
        place
            .edge
            .round(button)
            .accessibility_label(called)
            .on_click(move |_, window, cx| on_press(window, cx))
            .relative()
            .flex()
            .flex_none()
            .w_full()
            .h(metrics::CONTROL)
            .items_center()
            .px(metrics::FIELD_SPACE)
            .bg(ground)
            .children(place.name(cx))
            .child(
                div()
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || selector)
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(10.))
                    .text_role(TextRole::Body)
                    .children(self.picture.map(sign))
                    .child(div().min_w_0().truncate().child(self.label)),
            )
            .child(arrow(cx))
            .children(end)
            .children(ring)
    }
}

/// The end of a value that opens something.
pub(super) fn arrow(cx: &App) -> Div {
    div()
        .flex_none()
        .pl(px(10.))
        .text_color(tokens(cx).text.tertiary)
        .child(Glyph::new(Icon::Down, metrics::ICON_SMALL))
}

/// The ground of a field, with a soft glow round it while the person types there.
fn field(edge: Edge, focused: bool, cx: &App) -> Div {
    let t = tokens(cx);
    edge.round(div())
        .flex()
        .flex_1()
        .min_w_0()
        .bg(t.bg.field)
        .when(focused, |this| this.shadow(glow(t)))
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
    place: Place,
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
            place: Place::default(),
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

impl Field for TextField {
    fn placed(mut self, place: Place) -> AnyElement {
        self.place = place;
        div().flex().child(self).into_any_element()
    }
}

/// A press on the name of a field is meant for the field.
fn leads<S: Focusable>(name: Div, state: &Entity<S>) -> Div {
    let state = state.clone();
    name.on_mouse_down(MouseButton::Left, move |_, window, cx| {
        window.focus(&state.focus_handle(cx), cx);
        // Nothing round the field takes the keyboard from it.
        window.prevent_default();
    })
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut place = self.place;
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
            div().pr(END_SPACE).child(eye)
        });
        let called = place.called(self.name);
        let name = place.name(cx);
        // The words begin where the name ends.
        let side = if name.is_some() {
            px(0.)
        } else {
            metrics::FIELD_SPACE
        };
        let name = name.map(|name| leads(name, &self.state).ml(metrics::FIELD_SPACE));
        field(place.edge, focused, cx)
            .h(metrics::CONTROL)
            .items_center()
            .children(name)
            .child(
                Input::new(&self.state)
                    .large()
                    .appearance(false)
                    .pl(side)
                    .pr(metrics::FIELD_SPACE)
                    .aria_label(called)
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
            .children(place.end(px(0.)))
    }
}

/// What gpui-kit leaves round several lines of text by itself.
const KIT_SIDE: Pixels = px(10.);
const KIT_TOP: Pixels = px(8.);

/// Several lines of text; grows with them.
#[derive(IntoElement)]
pub struct TextArea {
    state: Entity<TextareaState>,
    name: SharedString,
    place: Place,
}

impl TextArea {
    pub fn new(state: &Entity<TextareaState>, name: impl Into<SharedString>) -> Self {
        Self {
            state: state.clone(),
            name: name.into(),
            place: Place::default(),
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

impl Field for TextArea {
    fn placed(mut self, place: Place) -> AnyElement {
        self.place = place;
        div().flex().child(self).into_any_element()
    }
}

impl RenderOnce for TextArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let place = self.place;
        let called = place.called(self.name);
        let focused = self.state.focus_handle(cx).is_focused(window);
        let name = place.name(cx).map(|name| {
            leads(name, &self.state)
                .pl(metrics::FIELD_SPACE)
                .pt(metrics::FIELD_TOP)
        });
        let is_beside = name.is_some() && !place.is_above;
        let side = if is_beside {
            px(0.)
        } else {
            metrics::FIELD_SPACE
        };
        field(place.edge, focused, cx)
            .when(place.is_above, Styled::flex_col)
            .children(name)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .pl(side - KIT_SIDE)
                    .pr(metrics::FIELD_SPACE - KIT_SIDE)
                    .py(metrics::FIELD_TOP - KIT_TOP)
                    .child(
                        Textarea::new(&self.state)
                            .appearance(false)
                            .aria_label(called)
                            .text_role(TextRole::Body),
                    ),
            )
    }
}
