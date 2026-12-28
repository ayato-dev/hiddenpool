//! Any of many: a list where each line is on or off. What a person ticks counts at once.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, px,
};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::spoken;
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::{Ui, extensions, i18n, profiles};

/// A line of the list.
#[derive(Clone)]
pub struct Line {
    pub id: SharedString,
    pub label: SharedString,
    /// Under the label: where it comes from, or why it cannot be chosen.
    pub detail: Option<SharedString>,
    pub picture: Rc<dyn Fn() -> AnyElement>,
    pub is_on: bool,
    pub is_enabled: bool,
}

/// Lines with a heading, if there is more than one kind of them.
pub struct Part {
    pub title: Option<SharedString>,
    pub lines: Vec<Line>,
}

type Parts = dyn Fn(&App) -> Vec<Part>;
type OnTick = dyn Fn(&str, bool, &mut Window, &mut App);

struct Ticks {
    /// As they were made when something has changed the last time.
    parts: Vec<Part>,
    make: Box<Parts>,
    on_tick: Rc<OnTick>,
    _changes: [Subscription; 3],
}

impl Ticks {
    fn new(make: Box<Parts>, on_tick: Rc<OnTick>, cx: &mut Context<Self>) -> Self {
        let ui = Ui::global(cx);
        let (library, profiles) = (ui.extensions.clone(), ui.profiles.clone());
        let browsers = ui.engines.clone();
        Self {
            parts: make(cx),
            make,
            on_tick,
            _changes: [
                cx.subscribe(&library, |this, _, _: &extensions::Changed, cx| {
                    this.refresh(cx);
                }),
                cx.subscribe(&profiles, |this, _, _: &profiles::Changed, cx| {
                    this.refresh(cx);
                }),
                cx.observe(&browsers, |this, _, cx| this.refresh(cx)),
            ],
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.parts = (self.make)(cx);
        cx.notify();
    }

    fn row(&self, line: Line, cx: &Context<Self>) -> impl IntoElement + use<> {
        let t = tokens(cx);
        let name = SharedString::from(format!("tick-{}", line.id));
        let (this, on_tick, id) = (cx.weak_entity(), Rc::clone(&self.on_tick), line.id);
        let change = move |is_on: bool, window: &mut Window, cx: &mut App| {
            on_tick(&id, is_on, window, cx);
            let _ = this.update(cx, Self::refresh);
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
                    .child(spoken(detail))
            }));
        CheckRow::new(name, line.label, line.is_on, change)
            .enabled(line.is_enabled)
            .child((line.picture)())
            .child(words)
    }
}

impl Render for Ticks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = dialog::lines();
        for (ix, part) in self.parts.iter().enumerate() {
            list = list.children(part.title.clone().map(|title| {
                div()
                    .flex_none()
                    // Nearer to its own lines than to those before it.
                    .when(ix > 0, |this| this.pt(metrics::LINE_SPACE))
                    .text_role(TextRole::Small)
                    .text_color(tokens(cx).text.tertiary)
                    .child(spoken(title))
            }));
            let lines = part.lines.iter();
            list = list.children(lines.map(|line| self.row(line.clone(), cx)));
        }
        list
    }
}

/// `parts` is asked again whenever extensions, profiles or browsers have changed. `on_tick` gets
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
    let list = cx.new(|cx| Ticks::new(Box::new(parts), Rc::new(on_tick), cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let done = Action::new(
            "ticks-done",
            i18n::text("tick.done", cx),
            ActionLook::Main,
            Window::close_dialog,
        );
        dialog::titled(dialog, title.clone(), metrics::WINDOW, cx)
            .child(Contents::new().child(list.clone()).buttons([done]))
    });
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

    use std::cell::Cell;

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

    /// Thousands of profiles are asked for every line.
    #[gpui_kit::test]
    fn the_lines_are_made_again_only_when_something_has_changed(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let made = Rc::new(Cell::new(0));
        let count = Rc::clone(&made);
        page.window.update(|window, cx| {
            let parts = move |_: &App| {
                count.set(count.get() + 1);
                Vec::new()
            };
            open("Extensions".into(), parts, |_, _, _, _| {}, window, cx);
        });
        page.settle();
        made.set(0);
        for _ in 0..3 {
            page.window.update(|window, _| window.refresh());
            page.window.run_until_parked();
        }
        assert_eq!(made.get(), 0);
        page.window.update(|_, cx| {
            let library = Ui::global(cx).extensions.clone();
            library.update(cx, |_, cx| cx.emit(extensions::Changed));
        });
        page.window.run_until_parked();
        assert_eq!(made.get(), 1);
    }

    #[gpui_kit::test]
    fn in_a_low_window_the_buttons_stay_where_they_are(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        page.window.simulate_resize(size(px(960.), px(600.)));
        page.window.update(|window, cx| {
            let line = |ix: usize| Line {
                id: ix.to_string().into(),
                label: "Notes".into(),
                detail: None,
                picture: Rc::new(|| div().into_any_element()),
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
