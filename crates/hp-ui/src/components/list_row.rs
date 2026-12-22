//! A row of a list from edge to edge (07 §3.6): a picture, a name with a line below it, a few
//! cells and, at the end, the one thing people do with it most.

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, ParentElement,
    RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

use super::Callback;
use super::check::CheckBox;
use super::feedback::{Hover, cover};
use crate::{Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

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
    /// The panel beside the list is about this row.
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

    /// The cell at the end. It lights up as soon as the pointer is over the row.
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
                px(76.)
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

    fn tail(end: End, id: &ElementId, lit: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        let t = tokens(cx);
        let layer = cover(id, lit, window, cx);
        let run = end.run;
        div()
            .id(id.clone())
            .role(Role::Button)
            .aria_label(end.label.clone())
            .relative()
            .flex_none()
            .h_full()
            .w(metrics::ROW_ACTION)
            .border_l_1()
            .border_color(t.line.cell)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                run(window, cx);
            })
            .child(layer)
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .whitespace_nowrap()
                    .text_role(TextRole::BodyStrong)
                    .text_color(if lit { t.accent.on } else { t.text.primary })
                    .child(PixelIcon::new(end.icon, metrics::ICON_SMALL))
                    .child(end.label),
            )
            .into_any_element()
    }
}

/// Children are the cells between the name and the end.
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
            .border_b_1()
            .border_color(t.line.cell)
            .when(over || state.open || state.checked, |this| {
                this.bg(t.bg.hover)
            })
            .on_click(move |event, window, cx| on_click(event, window, cx))
            .child(head)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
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
            .when(state.under_cursor, |this| {
                this.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border(px(2.))
                        .border_color(t.line.focus),
                )
            });
        hover.track(row)
    }
}
