//! A row of a list (07 §3.6): a picture, a name with a line below it, a few values and, at the
//! end, the one thing people do with it most.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, ParentElement,
    RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

use super::Callback;
use super::check::CheckBox;
use super::feedback::{Hover, ring};
use crate::motion::shade;
use crate::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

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

#[derive(IntoElement)]
pub struct ListRow {
    id: SharedString,
    name: SharedString,
    marks: Vec<AnyElement>,
    detail: SharedString,
    /// The second line tells about something that is wrong.
    troubled: bool,
    /// One line instead of two.
    dense: bool,
    picture: AnyElement,
    state: RowState,
    cells: Vec<AnyElement>,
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
            marks: Vec::new(),
            detail: SharedString::default(),
            troubled: false,
            dense: false,
            picture: picture.into_any_element(),
            state,
            cells: Vec::new(),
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

    /// One line: of the detail only trouble is shown, after the name.
    #[must_use]
    pub fn dense(mut self, dense: bool) -> Self {
        self.dense = dense;
        self
    }

    /// Small pictures after the name.
    #[must_use]
    pub fn mark(mut self, mark: impl IntoElement) -> Self {
        self.marks.push(mark.into_any_element());
        self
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

    /// `is_near`: the pointer is somewhere in the row.
    fn tail(
        end: End,
        id: &ElementId,
        is_near: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let t = tokens(cx);
        let hover = Hover::of(id, window, cx);
        let [_, over, pressed] = t.accent.grounds();
        // On the ground of a row under the pointer the button has to stay seen.
        let rest = if is_near { t.bg.pressed } else { t.bg.field };
        let ground = hover.choose([rest, over, pressed], cx);
        let ink = if hover.is_on(cx) {
            t.accent.on
        } else {
            t.text.primary
        };
        let ground = shade(id, "ground", ground, window, cx);
        let ink = shade(id, "ink", ink, window, cx);
        let run = end.run;
        let tail = div()
            .id(id.clone())
            .role(Role::Button)
            .aria_label(end.label.clone())
            .flex()
            .flex_none()
            .h(metrics::CONTROL_SMALL)
            .w(metrics::ROW_ACTION - px(12.))
            .mr(px(12.))
            .items_center()
            .justify_center()
            .gap(px(9.))
            .rounded(px(12.))
            .bg(ground)
            .whitespace_nowrap()
            .text_role(TextRole::BodyStrong)
            .text_color(ink)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                run(window, cx);
            })
            .child(Glyph::new(end.icon, metrics::ICON_SMALL))
            .child(end.label);
        hover.track(tail).into_any_element()
    }
}

/// Children are the values between the name and the end.
impl ParentElement for ListRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.cells.extend(elements);
    }
}

impl RenderOnce for ListRow {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let id = self.part("row");
        let hover = Hover::of(&id, window, cx);
        let over = hover.is_on(cx);
        let state = self.state;
        let head = self.head(window, cx);
        let end_id = self.part("end");
        let tail = self
            .end
            .take()
            .map(|end| Self::tail(end, &end_id, over, window, cx));
        let color = if self.troubled {
            t.signal.fg
        } else {
            t.text.tertiary
        };
        let detail = div()
            .truncate()
            .text_role(TextRole::Small)
            .text_color(color)
            .child(self.detail);
        let (beside_name, below_name) = match (self.dense, self.troubled) {
            (true, true) => (Some(detail.flex_1()), None),
            (true, false) => (None, None),
            (false, _) => (None, Some(detail.mt(px(2.)))),
        };
        let ground = if over || state.open || state.checked {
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
            .aria_label(self.name.clone())
            .aria_selected(state.checked)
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
                div()
                    .flex_1()
                    .min_w_0()
                    .pr(px(16.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_role(TextRole::Name)
                            .text_color(t.text.primary)
                            .child(div().truncate().child(self.name))
                            .children(self.marks)
                            .children(beside_name),
                    )
                    .children(below_name),
            )
            .children(self.cells)
            .children(tail)
            .children(ring);
        hover.track(row)
    }
}
