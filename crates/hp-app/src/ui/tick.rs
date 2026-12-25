//! Any of many: a list where each line is on or off. What a person ticks counts at once.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog::{self, Contents};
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
    window.open_dialog(cx, move |dialog, window, cx| {
        let t = tokens(cx);
        let mut list = dialog::list("ticks", window);
        for (ix, part) in parts(cx).into_iter().enumerate() {
            list = list.children(part.title.map(|title| {
                div()
                    .flex_none()
                    // Nearer to its own lines than to those before it.
                    .when(ix > 0, |this| this.pt(metrics::LINE_SPACE))
                    .text_role(TextRole::Small)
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
        dialog::titled(dialog, title.clone(), metrics::WINDOW, cx)
            .child(Contents::new().child(list).buttons([done]))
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
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        // A line without a detail is as high as the others.
        .min_h(px(40.))
        .justify_center()
        .child(
            div()
                .truncate()
                .text_role(TextRole::Name)
                .child(line.label.clone()),
        )
        .children(line.detail.map(|detail| {
            div()
                .truncate()
                .text_role(TextRole::Small)
                .text_color(t.text.tertiary)
                .child(detail)
        }));
    CheckRow::new(name, line.label, line.is_on, change)
        .enabled(line.is_enabled)
        .child(line.picture)
        .child(words)
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

    use gpui_kit::{Bounds, Pixels, ScrollDelta, ScrollEvent, TestAppContext, point, size};

    use super::*;
    use crate::ui::testing::Page;

    /// The first line, and the button under the list.
    fn places(page: &mut Page) -> [Bounds<Pixels>; 2] {
        // What was moving when it was last drawn has come to its place by now.
        page.window.update(|window, _| window.refresh());
        page.window.run_until_parked();
        ["tick-0", "ticks-done"].map(|name| page.window.debug_bounds(name).unwrap())
    }

    #[gpui_kit::test]
    fn in_a_low_window_only_the_list_scrolls(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        page.window.simulate_resize(size(px(960.), px(600.)));
        page.window.update(|window, cx| {
            let line = |ix: usize| Line {
                id: ix.to_string().into(),
                label: "Notes".into(),
                detail: None,
                picture: div().into_any_element(),
                is_on: false,
                is_enabled: true,
            };
            let parts = move |_: &App| {
                let lines = (0..20).map(line).collect();
                vec![Part { title: None, lines }]
            };
            open("Extensions".into(), parts, |_, _, _, _| {}, window, cx);
        });
        page.settle();
        let [line, done] = places(&mut page);
        page.window.simulate_event(ScrollEvent {
            position: line.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-30.))),
            ..ScrollEvent::default()
        });
        assert_eq!(places(&mut page), [line - point(px(0.), px(30.)), done]);
    }
}
