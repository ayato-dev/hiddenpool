//! The panel that adds proxies: whatever a provider has given is pasted here, one proxy a
//! line (07 §4.5). It lives as long as the page, so what was pasted is still there when the
//! panel opens again.

use std::time::Duration;

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, px,
};
use hp_domain::RouteId;
use hp_domain::command::routes::{ImportedLine, LineResult, Reading, RouteImport};
use hp_domain::route::{Password, Protocol};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::{FormRow, TextArea};
use hp_ui::components::menu::MenuCell;
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::{entries, words};
use crate::ui::profiles::chosen;
use crate::ui::{Ui, i18n, window};

/// The list is read this long after the last letter.
const TYPING: Duration = Duration::from_millis(150);
/// Bad lines shown one by one; the rest are only counted.
const SHOWN_PROBLEMS: usize = 6;

/// The proxies that were added.
pub struct Added(pub Vec<RouteId>);

pub struct Add {
    text: Entity<TextareaState>,
    /// The kind of the lines that do not name one.
    protocol: Protocol,
    unclear: Option<Reading>,
    /// What the core has understood.
    lines: Vec<ImportedLine>,
    problem: Option<SharedString>,
    reading: Task<()>,
    busy: bool,
    _subscriptions: [Subscription; 1],
}

impl EventEmitter<Added> for Add {}

impl Add {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(8, 16)
                .placeholder("198.51.100.4:1080:login:password\nsocks5://login:password@host:1080")
        });
        Self {
            _subscriptions: [cx.subscribe(&text, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.read_soon(cx);
                }
            })],
            text,
            protocol: Protocol::Unknown,
            unclear: None,
            lines: Vec::new(),
            problem: None,
            reading: Task::ready(()),
            busy: false,
        }
    }

    /// Call when the panel is shown.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |text, cx| text.focus(window, cx));
    }

    #[cfg(feature = "test-support")]
    pub fn pretend_paste(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        self.text
            .update(cx, |field, cx| field.set_value(text, window, cx));
        self.read_soon(cx);
    }

    fn request(&self, dry_run: bool, cx: &App) -> RouteImport {
        RouteImport {
            text: Password::new(self.text.read(cx).value().to_string()),
            protocol: Some(self.protocol.clone()),
            name_prefix: None,
            unclear: self.unclear,
            dry_run,
        }
    }

    fn read_soon(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        self.reading = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING).await;
            let Ok(answer) = this.update(cx, |this, cx| {
                let request = this.request(true, cx);
                Ui::global(cx).core.call(request)
            }) else {
                return;
            };
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(read) => this.lines = read.lines,
                    Err(error) => {
                        this.lines = Vec::new();
                        this.problem = Some(window::explain(&error, cx));
                    }
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    fn count(&self, wanted: impl Fn(&LineResult) -> bool) -> usize {
        self.lines
            .iter()
            .filter(|line| wanted(&line.result))
            .count()
    }

    fn new_ones(&self) -> usize {
        self.count(|result| matches!(result, LineResult::New { .. }))
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.new_ones() == 0 {
            return;
        }
        self.busy = true;
        let answer = Ui::global(cx).core.call(self.request(false, cx));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match answer {
                    Ok(done) => {
                        this.text
                            .update(cx, |text, cx| text.set_value("", window, cx));
                        this.lines = Vec::new();
                        this.unclear = None;
                        let added = done.lines.iter().filter_map(|line| match &line.result {
                            LineResult::New { route_id, .. } => *route_id,
                            _ => None,
                        });
                        cx.emit(Added(added.collect()));
                    }
                    Err(error) => this.problem = Some(window::explain(&error, cx)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn kinds(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let name = if self.protocol == Protocol::Unknown {
            i18n::text("proxies.find_out", cx)
        } else {
            words::protocol(&self.protocol, cx)
        };
        // Lists without protocols never hold Shadowsocks: it needs a cipher.
        let offered = [Protocol::Unknown]
            .into_iter()
            .chain(entries::PROTOCOLS[..4].iter().cloned());
        let entries = entries::protocols(
            self.protocol.clone(),
            offered.collect(),
            move |protocol, _, cx| {
                this.update(cx, |this, cx| {
                    this.protocol = protocol;
                    this.read_soon(cx);
                });
            },
        );
        let title = i18n::text_with("proxies.kind_is", "name", &name, cx);
        MenuCell::new("new-proxy-kind", title, chosen(name, None), entries)
    }

    /// `1.1.1.1:80:2.2.2.2:90` may be read in two ways, and only the person knows in which.
    fn question(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let is_asked = self.unclear.is_some()
            || self.count(|result| matches!(result, LineResult::Unclear)) > 0;
        if !is_asked {
            return None;
        }
        let this = cx.entity();
        let answers = [
            (Reading::AddressFirst, "proxies.unclear.address_first"),
            (Reading::LoginFirst, "proxies.unclear.login_first"),
        ]
        .map(|(reading, label)| {
            let this = this.clone();
            let is_chosen = self.unclear == Some(reading);
            Choice::new(i18n::text(label, cx), is_chosen, move |_, cx| {
                this.update(cx, |this, cx| {
                    this.unclear = Some(reading);
                    this.read_soon(cx);
                });
            })
        });
        let name = i18n::text("proxies.unclear.title", cx);
        let choices = Choices::new("unclear-lines", name.clone(), answers).wide();
        Some(
            div()
                .child(self.line(name, false, cx))
                .child(
                    div()
                        .flex()
                        .h(metrics::FORM_ROW)
                        .border_b_1()
                        .border_color(tokens(cx).line.cell)
                        .child(choices),
                )
                .into_any_element(),
        )
    }

    #[allow(clippy::unused_self, reason = "one of the lines of this panel")]
    fn line(&self, text: SharedString, wrong: bool, cx: &App) -> impl IntoElement + use<> {
        let t = tokens(cx);
        div()
            .px(metrics::CELL)
            .py(px(12.))
            .border_b_1()
            .border_color(t.line.cell)
            .text_role(TextRole::Body)
            .text_color(if wrong { t.signal.fg } else { t.text.secondary })
            .child(text)
    }

    /// What will not be added, and why.
    fn left_out(&self, cx: &App) -> Vec<AnyElement> {
        let mut lines = Vec::new();
        let known = self.count(|result| {
            matches!(
                result,
                LineResult::Known { .. } | LineResult::Repeated { .. }
            )
        });
        if known > 0 {
            let text = i18n::text_counted("proxies.already_here", known, cx);
            lines.push(self.line(text, false, cx).into_any_element());
        }
        let bad = self.lines.iter().filter_map(|line| match &line.result {
            LineResult::Bad(problem) => Some((line.line, problem)),
            _ => None,
        });
        let bad: Vec<_> = bad.collect();
        for (number, problem) in bad.iter().take(SHOWN_PROBLEMS) {
            let (number, problem) = (number.to_string(), words::line_problem(problem, cx));
            let values = [("number", &*number), ("problem", &*problem)];
            let text = i18n::locale(cx).fill("proxies.line.at", &values).into();
            lines.push(self.line(text, true, cx).into_any_element());
        }
        if bad.len() > SHOWN_PROBLEMS {
            let more = bad.len() - SHOWN_PROBLEMS;
            let text = i18n::text_counted("proxies.line.more", more, cx);
            lines.push(self.line(text, true, cx).into_any_element());
        }
        lines
    }
}

impl Render for Add {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let this = cx.entity();
        let count = self.new_ones();
        let press = if count == 0 {
            i18n::text("proxies.add_none", cx)
        } else {
            i18n::text_counted("proxies.add_many", count, cx)
        };
        let look = if count == 0 {
            ActionLook::Quiet
        } else {
            ActionLook::Main
        };
        let question = self.question(cx);
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .id("new-proxies-fields")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .px(metrics::CELL)
                            .py(px(20.))
                            .border_b_1()
                            .border_color(t.line.cell)
                            .text_role(TextRole::Panel)
                            .child(i18n::text("proxies.new", cx)),
                    )
                    .child(
                        FormRow::new(i18n::text("proxies.paste", cx))
                            .stacked()
                            .problem(self.problem.clone())
                            .child(TextArea::new(&self.text, i18n::text("proxies.paste", cx))),
                    )
                    .child(FormRow::new(i18n::text("proxies.kind", cx)).child(self.kinds(cx)))
                    .children(question)
                    .children(self.left_out(cx)),
            )
            .child(
                div()
                    .flex_none()
                    .h(metrics::PAGE_BAR)
                    .border_t_1()
                    .border_color(t.line.cell)
                    .child(Action::new("add-pasted", press, look, move |window, cx| {
                        this.update(cx, |this, cx| this.add(window, cx));
                    })),
            )
    }
}
