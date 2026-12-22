//! Any of many: a list where each line is on or off. What a person ticks counts at once.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog;
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::i18n;

/// A line of the list.
pub struct Line {
    pub id: SharedString,
    pub label: SharedString,
    /// Under the label: where it comes from, or why it cannot be chosen.
    pub detail: Option<SharedString>,
    pub picture: AnyElement,
    pub is_on: bool,
    pub is_enabled: bool,
}

/// Lines with a heading, if there is more than one kind of them.
pub struct Part {
    pub title: Option<SharedString>,
    pub lines: Vec<Line>,
}

/// `parts` is asked again before every picture, so the list always shows what is. `on_tick` gets
/// the line and what it is to become.
pub fn open(
    title: SharedString,
    parts: impl Fn(&App) -> Vec<Part> + 'static,
    on_tick: impl Fn(&str, bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let on_tick: Rc<OnTick> = Rc::new(on_tick);
    window.open_dialog(cx, move |dialog, _, cx| {
        let t = tokens(cx);
        let mut list = div().id("ticks").max_h(px(440.)).overflow_y_scroll();
        for part in parts(cx) {
            list = list.children(part.title.map(|title| {
                div()
                    .px(metrics::CELL)
                    .pt(px(18.))
                    .pb(px(8.))
                    .text_role(TextRole::BodyStrong)
                    .text_color(t.text.tertiary)
                    .child(title)
            }));
            for line in part.lines {
                list = list.child(row(line, Rc::clone(&on_tick), cx));
            }
        }
        let done = Action::new(
            "ticks-done",
            i18n::text("tick.done", cx),
            ActionLook::Main,
            Window::close_dialog,
        );
        dialog::titled(dialog, title.clone(), metrics::DIALOG, cx).child(
            div()
                .border_t_1()
                .border_color(t.line.cell)
                .child(list)
                .child(
                    div()
                        .h(metrics::PAGE_BAR)
                        .border_t_1()
                        .border_color(t.line.cell)
                        .child(done),
                ),
        )
    });
}

type OnTick = dyn Fn(&str, bool, &mut Window, &mut App);

fn row(line: Line, on_tick: Rc<OnTick>, cx: &App) -> impl IntoElement {
    let t = tokens(cx);
    let (id, name) = (
        line.id.clone(),
        SharedString::from(format!("tick-{}", line.id)),
    );
    let change = move |is_on: bool, window: &mut Window, cx: &mut App| {
        on_tick(&id, is_on, window, cx);
        window.refresh();
    };
    let words = div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_role(TextRole::Body)
                .child(line.label.clone()),
        )
        .children(line.detail.map(|detail| {
            div()
                .truncate()
                .text_role(TextRole::Small)
                .text_color(t.text.tertiary)
                .child(detail)
        }));
    div().border_b_1().border_color(t.line.cell).child(
        CheckRow::new(name, line.label, line.is_on, change)
            .enabled(line.is_enabled)
            .child(line.picture)
            .child(words),
    )
}
