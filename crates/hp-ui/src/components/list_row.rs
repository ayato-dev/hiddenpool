//! A row of a list (07 §3.6): a picture, a name with a line below it, a few values and, at the
//! end, the one thing people do with it most.

use std::rc::Rc;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement, Pixels, RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement,
    Styled as _, Window, div, px,
};

use super::Callback;
use super::check::CheckBox;
use super::feedback::{Hover, is_press, ring};
use super::form::sign;
use crate::motion::shade;
use crate::{Glyph, Icon, TextRole, TextStyled as _, Tokens, metrics, tokens};

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// How a row stands among the others.
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent marks of one row"
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RowState {
    pub checked: bool,
    /// Something in the list is checked, so every row shows its box.
    pub choosing: bool,
    /// The open window is about this row.
    pub open: bool,
    /// The keyboard is here.
    pub under_cursor: bool,
}

struct End {
    icon: Icon,
    label: SharedString,
    run: Callback,
}

/// A value of a row that a press changes. It looks like the button at the end, only quieter.
pub struct RowField {
    id: SharedString,
    picture: AnyElement,
    value: SharedString,
    /// What a press does, for a screen reader.
    name: SharedString,
    is_alarming: bool,
    run: Callback,
}

impl RowField {
    pub fn new(
        id: impl Into<SharedString>,
        picture: impl IntoElement,
        value: impl Into<SharedString>,
        name: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            picture: picture.into_any_element(),
            value: value.into(),
            name: name.into(),
            is_alarming: false,
            run: Rc::new(run),
        }
    }

    /// The value is not what the person has chosen.
    #[must_use]
    pub fn alarming(mut self, is_alarming: bool) -> Self {
        self.is_alarming = is_alarming;
        self
    }

    fn render(self, is_lit: bool, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let id = ElementId::from(self.id.clone());
        let hover = Hover::of(&id, window, cx);
        let ground = hover.choose([control_ground(is_lit, t), t.bg.pressed, t.bg.pressed], cx);
        let ground = shade(&id, "ground", ground, window, cx);
        let ink = if self.is_alarming {
            t.signal.fg
        } else if hover.is_on(cx) {
            t.text.primary
        } else {
            t.text.secondary
        };
        let (run, selector) = (self.run, self.id);
        let field = div()
            .id(id)
            .debug_selector(move || selector.to_string())
            .role(Role::Button)
            .aria_label(self.name)
            .flex()
            .w_full()
            .h(metrics::CONTROL_SMALL)
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .rounded(metrics::RADIUS_SMALL)
            .bg(ground)
            .text_color(ink)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                run(window, cx);
            })
            .child(sign(self.picture))
            .child(div().flex_1().min_w_0().truncate().child(self.value))
            .child(
                div()
                    .text_color(t.text.tertiary)
                    .child(Glyph::new(Icon::Down, metrics::ICON_SMALL)),
            );
        hover.track(field)
    }
}

/// The ground of what can be pressed in a row. `is_lit`: the row has a ground of its own, and
/// there it has to stay seen.
fn control_ground(is_lit: bool, t: &Tokens) -> Hsla {
    if is_lit { t.bg.hover } else { t.bg.field }
}

/// Two lines of a row, or the only one. They lie at the same heights in all its parts.
pub fn lines(first: impl IntoElement, second: Option<impl IntoElement>) -> Div {
    let line = || div().flex().items_center().min_w_0().h(metrics::ROW_LINE);
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(metrics::ROW_LINE_SPACE)
        .child(line().child(first))
        .children(second.map(|second| line().child(second)))
}

enum Value {
    Shown(AnyElement),
    Field(RowField),
}

/// Something in a row, and how a screen reader says it.
struct Told<T> {
    words: SharedString,
    shown: T,
}

#[derive(IntoElement)]
pub struct ListRow {
    id: SharedString,
    name: SharedString,
    /// What goes on with it. The picture and the button show that.
    doing: SharedString,
    marks: Vec<Told<AnyElement>>,
    detail: SharedString,
    /// The second line tells about something that is wrong.
    troubled: bool,
    /// One line instead of two.
    dense: bool,
    picture: AnyElement,
    state: RowState,
    values: Vec<(Pixels, Told<Value>)>,
    /// Between the name, the values and the button.
    space: Pixels,
    end: Option<End>,
    on_click: OnClick,
    on_check: OnClick,
}

impl ListRow {
    /// `on_click` gets the clicks on the row, `on_check` those on the picture or the box.
    pub fn new(
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        picture: impl IntoElement,
        state: RowState,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_check: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            doing: SharedString::default(),
            marks: Vec::new(),
            detail: SharedString::default(),
            troubled: false,
            dense: false,
            picture: picture.into_any_element(),
            state,
            values: Vec::new(),
            space: metrics::ROW_VALUE_SPACE,
            end: None,
            on_click: Rc::new(on_click),
            on_check: Rc::new(on_check),
        }
    }

    /// The second line.
    #[must_use]
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = detail.into();
        self
    }

    /// In the place of the second line: what is wrong.
    #[must_use]
    pub fn trouble(mut self, trouble: Option<SharedString>) -> Self {
        if let Some(trouble) = trouble {
            self.detail = trouble;
            self.troubled = true;
        }
        self
    }

    /// One line: of the detail only trouble is told, by a sign after the name.
    #[must_use]
    pub fn dense(mut self, dense: bool) -> Self {
        self.dense = dense;
        self
    }

    /// What goes on with it, for a screen reader: others see the picture and the button.
    #[must_use]
    pub fn doing(mut self, words: impl Into<SharedString>) -> Self {
        self.doing = words.into();
        self
    }

    /// A small picture after the name, and what it means.
    #[must_use]
    pub fn mark(mut self, mark: impl IntoElement, words: impl Into<SharedString>) -> Self {
        self.marks.push(Told {
            words: words.into(),
            shown: mark.into_any_element(),
        });
        self
    }

    /// The room between the name, the values and the button: the same everywhere in the row.
    #[must_use]
    pub fn space(mut self, space: Pixels) -> Self {
        self.space = space;
        self
    }

    /// Words to read, `width` wide.
    #[must_use]
    pub fn told(self, width: Pixels, words: SharedString) -> Self {
        let shown = div().truncate().child(words.clone());
        self.value(width, shown, words)
    }

    /// Something else to look at, `width` wide, and its words.
    #[must_use]
    pub fn value(
        mut self,
        width: Pixels,
        value: impl IntoElement,
        words: impl Into<SharedString>,
    ) -> Self {
        let value = Told {
            words: words.into(),
            shown: Value::Shown(value.into_any_element()),
        };
        self.values.push((width, value));
        self
    }

    /// A value that a press changes, `width` wide.
    #[must_use]
    pub fn field(mut self, width: Pixels, field: RowField) -> Self {
        let value = Told {
            words: field.value.clone(),
            shown: Value::Field(field),
        };
        self.values.push((width, value));
        self
    }

    /// All that is in the row, from its name on. Somebody who does not see it goes from row to
    /// row, and hears only what a row is called.
    fn spoken(&self) -> SharedString {
        let marks = self.marks.iter().map(|mark| &mark.words);
        let values = self.values.iter().map(|(_, value)| &value.words);
        let words = [&self.name, &self.doing].into_iter().chain(marks);
        let mut spoken: Vec<&str> = Vec::new();
        for words in words.chain([&self.detail]).chain(values) {
            if !words.is_empty() && !spoken.contains(&&**words) {
                spoken.push(words);
            }
        }
        spoken.join(", ").into()
    }

    /// The button at the end. It lights up as soon as the pointer is over the row.
    #[must_use]
    pub fn end(
        mut self,
        icon: Icon,
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.end = Some(End {
            icon,
            label: label.into(),
            run: Rc::new(run),
        });
        self
    }

    fn part(&self, name: &'static str) -> ElementId {
        (ElementId::from(self.id.clone()), name).into()
    }

    /// The picture, which gives way to the box under the pointer.
    fn head(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let id = self.part("check");
        let hover = Hover::of(&id, window, cx);
        let shows_box = self.state.choosing || self.state.checked || hover.is_on(cx);
        let on_check = Rc::clone(&self.on_check);
        let picture = std::mem::replace(&mut self.picture, div().into_any_element());
        let head: Stateful<_> = div()
            .id(id)
            .flex()
            .flex_none()
            .h_full()
            .w(if self.dense {
                metrics::ROW_HEAD_DENSE
            } else {
                metrics::ROW_HEAD
            })
            .items_center()
            .justify_center()
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                on_check(event, window, cx);
            });
        hover
            .track(head)
            .child(if shows_box {
                CheckBox::new(self.state.checked).into_any_element()
            } else {
                picture
            })
            .into_any_element()
    }

    /// `is_lit`: the row lies on a ground of its own.
    fn tail(
        end: End,
        id: &ElementId,
        is_lit: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let t = tokens(cx);
        let hover = Hover::of(id, window, cx);
        let [_, over, pressed] = t.accent.grounds();
        let ground = hover.choose([control_ground(is_lit, t), over, pressed], cx);
        let ink = if hover.is_on(cx) {
            t.accent.on
        } else {
            t.text.primary
        };
        let ground = shade(id, "ground", ground, window, cx);
        let ink = shade(id, "ink", ink, window, cx);
        let (run, name) = (end.run, id.to_string());
        let tail = div()
            .id(id.clone())
            // How a test finds what to press; nothing outside the tests.
            .debug_selector(move || name)
            .role(Role::Button)
            .aria_label(end.label.clone())
            .flex()
            .flex_none()
            .h(metrics::CONTROL_SMALL)
            .w(metrics::ROW_ACTION - metrics::ROW_ACTION_SPACE)
            .mr(metrics::ROW_ACTION_SPACE)
            .items_center()
            .justify_center()
            .gap(px(9.))
            .px(px(8.))
            .rounded(metrics::RADIUS_SMALL)
            .bg(ground)
            .text_role(TextRole::BodyStrong)
            .text_color(ink)
            .on_click(move |click, window, cx| {
                cx.stop_propagation();
                if is_press(click) {
                    run(window, cx);
                }
            })
            .child(Glyph::new(end.icon, metrics::ICON_SMALL))
            .child(div().min_w_0().truncate().child(end.label));
        hover.track(tail).into_any_element()
    }
}

impl RenderOnce for ListRow {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let spoken = self.spoken();
        let id = self.part("row");
        let hover = Hover::of(&id, window, cx);
        let state = self.state;
        let is_lit = hover.is_on(cx) || state.open || state.checked;
        let head = self.head(window, cx);
        let end_id = self.part("end");
        let tail = self
            .end
            .take()
            .map(|end| Self::tail(end, &end_id, is_lit, window, cx));
        let values: Vec<AnyElement> = std::mem::take(&mut self.values)
            .into_iter()
            .map(|(width, value)| {
                let value = match value.shown {
                    Value::Shown(element) => element,
                    Value::Field(field) => field.render(is_lit, window, cx).into_any_element(),
                };
                div()
                    .flex_none()
                    .w(width)
                    .mr(self.space)
                    .text_role(TextRole::Body)
                    .text_color(t.text.secondary)
                    .child(value)
                    .into_any_element()
            })
            .collect();
        let color = if self.troubled {
            t.signal.fg
        } else {
            t.text.tertiary
        };
        let trouble = (self.dense && self.troubled).then(|| {
            let words = self.detail.clone();
            div()
                .id(self.part("trouble"))
                .role(Role::Image)
                .aria_label(words.clone())
                .flex_none()
                .text_color(color)
                .tooltip(move |window, cx| Tooltip::new(words.clone()).build(window, cx))
                .child(Glyph::new(Icon::Alert, metrics::ICON_SMALL))
        });
        let below_name = (!self.dense).then(|| {
            div()
                .truncate()
                .text_role(TextRole::Small)
                .text_color(color)
                .child(self.detail)
        });
        let ground = if is_lit {
            t.bg.field
        } else {
            t.bg.field.opacity(0.)
        };
        let ground = shade(&id, "ground", ground, window, cx);
        let ring = state.under_cursor.then(|| ring(metrics::RADIUS_ROW, cx));
        let on_click = self.on_click;
        let row = div()
            .id(id)
            .role(Role::ListBoxOption)
            .aria_label(spoken)
            .aria_selected(state.checked)
            .when(
                state.under_cursor,
                StatefulInteractiveElement::aria_active_descendant,
            )
            .relative()
            .flex()
            .w_full()
            .h(if self.dense {
                metrics::ROW_DENSE
            } else {
                metrics::ROW
            })
            .items_center()
            .rounded(metrics::RADIUS_ROW)
            .bg(ground)
            .on_click(move |event, window, cx| on_click(event, window, cx))
            .child(head)
            .child(
                lines(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(8.))
                        .text_role(TextRole::Name)
                        .text_color(t.text.primary)
                        .child(div().truncate().child(self.name))
                        .children(self.marks.into_iter().map(|mark| mark.shown))
                        .children(trouble),
                    below_name,
                )
                .flex_1()
                .pr(self.space),
            )
            .children(values)
            .children(tail)
            .children(ring);
        hover.track(row)
    }
}
