//! Many proxies at once: whatever a provider has given is pasted here, one proxy a line, or
//! comes as files.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Entity, EventEmitter, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, Window, div, px,
};
use hp_domain::RouteId;
use hp_domain::command::routes::{ImportedLine, LineResult, Reading, RouteImport};
use hp_domain::command::subscriptions::SubscriptionAdd;
use hp_domain::error::CommandError;
use hp_domain::profile::RouteName;
use hp_domain::route::{Password, Protocol, is_conf};
use hp_domain::subscription::address_of;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::{FormRow, TextArea};
use hp_ui::components::menu::MenuButton;
use hp_ui::{Icon, metrics};

use super::{Added, read_text};
use crate::ui::card::Refused;
use crate::ui::files::{self, Wanted};
use crate::ui::profiles::chosen;
use crate::ui::proxies::{entries, words};
use crate::ui::{Ui, card, exchange, i18n, window};
use url::Url;

/// The list is read this long after the last letter.
const TYPING: Duration = Duration::from_millis(150);
/// Bad lines shown one by one; the rest are only counted.
const SHOWN_PROBLEMS: usize = 6;

/// The name of a file and what the core has understood of it: nothing when it is no list at all.
type Read = (String, Result<Vec<ImportedLine>, CommandError>);

pub struct List {
    text: Entity<TextareaState>,
    /// The address of one, when nothing else is pasted.
    subscription: Option<Url>,
    /// The kind of the lines that do not name one.
    protocol: Protocol,
    unclear: Option<Reading>,
    /// What the core has understood.
    lines: Vec<ImportedLine>,
    problem: Option<SharedString>,
    reading: Task<()>,
    busy: bool,
    /// Files that have come while something else is being added.
    waiting: Vec<PathBuf>,
    _subscriptions: [Subscription; 1],
}

impl EventEmitter<Added> for List {}
impl EventEmitter<Refused> for List {}

impl List {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            TextArea::state(8, 16, window, cx)
                .placeholder("198.51.100.4:1080:login:password\nsocks5://login:password@host:1080")
        });
        Self {
            _subscriptions: [cx.subscribe(&text, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.read_soon(cx);
                }
            })],
            text,
            subscription: None,
            protocol: Protocol::Unknown,
            unclear: None,
            lines: Vec::new(),
            problem: None,
            reading: Task::ready(()),
            busy: false,
            waiting: Vec::new(),
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |text, cx| text.focus(window, cx));
    }

    pub fn take_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        self.text
            .update(cx, |field, cx| field.set_value(text, window, cx));
        self.read_soon(cx);
    }

    fn choose_files(window: &mut Window, cx: &mut Context<Self>) {
        let chosen = files::choose_many(Wanted::Files, cx);
        cx.spawn_in(window, async move |this, cx| {
            if let Some(files) = chosen.await {
                let _ = this.update_in(cx, |this, window, cx| this.take_files(files, window, cx));
            }
        })
        .detach();
    }

    pub fn take_files(&mut self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.waiting.extend(files);
        if !self.busy {
            self.problem = None;
            self.add_files(window, cx);
        }
    }

    /// Adds what is in the files at once: there is nothing in them to look at first.
    fn add_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let files = std::mem::take(&mut self.waiting);
        if files.is_empty() {
            return;
        }
        self.busy = true;
        cx.notify();
        let core = Ui::global(cx).core.clone();
        let protocol = self.protocol.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut read = Vec::new();
            for file in files {
                let name = file.file_stem().unwrap_or_default();
                let name = name.to_string_lossy().into_owned();
                let text = cx.background_spawn(async move { read_text(&file) }).await;
                let Some(text) = text else {
                    read.push((name, Ok(Vec::new())));
                    continue;
                };
                let request = RouteImport {
                    name_prefix: is_conf(&text).then(|| RouteName::new(&name).ok()).flatten(),
                    text: Password::new(text),
                    protocol: Some(protocol.clone()),
                    unclear: Some(Reading::AddressFirst),
                    dry_run: false,
                };
                let lines = core.call(request).await.map(|done| done.lines);
                read.push((name, lines));
            }
            let lines = read.iter().filter_map(|(_, lines)| lines.as_ref().ok());
            let added: Vec<_> = lines.flatten().filter_map(added).collect();
            let has_come = !added.is_empty();
            let problem = AsyncApp::update(cx, |cx| problem_of(&read, has_come, cx));
            let heard = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                if has_come {
                    cx.emit(Added::Proxies(added));
                } else {
                    this.problem.clone_from(&problem);
                    if let Some(problem) = problem.clone() {
                        cx.emit(Refused(problem));
                    }
                }
                this.add_files(window, cx);
                cx.notify();
            });
            // Its place in the window goes with the window.
            if let Some(problem) = problem.filter(|_| has_come || heard.is_err()) {
                AsyncApp::update(cx, |cx| window::tell_error(&problem, cx));
            }
        })
        .detach();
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
        self.subscription = address_of(&self.text.read(cx).value());
        if self.subscription.is_some() {
            self.lines = Vec::new();
            self.reading = Task::ready(());
            cx.notify();
            return;
        }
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

    /// The text `added` is in the list of proxies now. What was written since then stays.
    fn clear(&mut self, added: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.text.read(cx).value() != added {
            return self.read_soon(cx);
        }
        self.text
            .update(cx, |text, cx| text.set_value("", window, cx));
        self.subscription = None;
        self.lines = Vec::new();
        self.unclear = None;
    }

    fn subscribe(&mut self, url: &Url, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        let sent = self.text.read(cx).value();
        let request = SubscriptionAdd {
            url: Password::new(url.to_string()),
            name: None,
        };
        let answer = Ui::global(cx).core.call(request);
        exchange::hear(answer, window, cx, move |this, answer, window, cx| {
            this.busy = false;
            match answer {
                Ok(card) => {
                    this.clear(&sent, window, cx);
                    let proxies = Ui::global(cx).proxies.clone();
                    proxies.update(cx, |proxies, cx| proxies.learn_subscription(card, cx));
                    cx.emit(Added::Subscription);
                }
                Err(error) => this.refuse(&error, cx),
            }
            this.add_files(window, cx);
        });
        cx.notify();
    }

    /// Tells of it here, and to whoever has closed the window.
    fn refuse(&mut self, error: &CommandError, cx: &mut Context<Self>) {
        let problem = window::explain(error, cx);
        self.problem = Some(problem.clone());
        cx.emit(Refused(problem));
    }

    fn new_ones(&self) -> usize {
        count(&self.lines, |result| {
            matches!(result, LineResult::New { .. })
        })
    }

    fn renewed_ones(&self) -> usize {
        count(&self.lines, |result| {
            matches!(result, LineResult::Renewed { .. })
        })
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Some(url) = self.subscription.clone() {
            self.subscribe(&url, window, cx);
            return;
        }
        if self.new_ones() + self.renewed_ones() == 0 {
            return;
        }
        self.busy = true;
        cx.notify();
        let sent = self.text.read(cx).value();
        let answer = Ui::global(cx).core.call(self.request(false, cx));
        exchange::hear(answer, window, cx, move |this, answer, window, cx| {
            this.busy = false;
            match answer {
                Ok(done) => {
                    this.clear(&sent, window, cx);
                    let added = done.lines.iter().filter_map(added);
                    cx.emit(Added::Proxies(added.collect()));
                }
                Err(error) => this.refuse(&error, cx),
            }
            this.add_files(window, cx);
        });
    }

    fn kinds(&self, cx: &mut Context<Self>) -> MenuButton {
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
        MenuButton::new("new-proxy-kind", name.clone(), chosen(name, None), entries)
    }

    /// `1.1.1.1:80:2.2.2.2:90` may be read in two ways, and only the person knows in which.
    fn question(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let is_asked = self.unclear.is_some()
            || count(&self.lines, |result| matches!(result, LineResult::Unclear)) > 0;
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
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(card::words(name, cx))
                .child(div().flex().child(choices))
                .into_any_element(),
        )
    }
}

fn count(lines: &[ImportedLine], wanted: impl Fn(&LineResult) -> bool) -> usize {
    let lines = lines.iter().filter(|line| wanted(&line.result));
    lines.count()
}

fn added(line: &ImportedLine) -> Option<RouteId> {
    match &line.result {
        LineResult::New { route_id, .. } => *route_id,
        LineResult::Renewed { route_id, .. } => Some(*route_id),
        _ => None,
    }
}

/// What is not simply added of a list, and why. `true`: something is wrong with it.
fn left_out(lines: &[ImportedLine], cx: &App) -> Vec<(SharedString, bool)> {
    let mut told = Vec::new();
    let known = count(lines, |result| {
        matches!(
            result,
            LineResult::Known { .. } | LineResult::Repeated { .. }
        )
    });
    if known > 0 {
        let text = i18n::text_counted("proxies.already_here", known, cx);
        told.push((text, false));
    }
    let renewed = count(lines, |result| matches!(result, LineResult::Renewed { .. }));
    if renewed > 0 {
        let text = i18n::text_counted("proxies.renewed", renewed, cx);
        told.push((text, false));
    }
    let file = lines.iter().find_map(|line| match &line.result {
        LineResult::BadFile(problem) => Some(words::file_problem(problem, cx)),
        _ => None,
    });
    told.extend(file.map(|text| (text, true)));
    let bad = lines.iter().filter_map(|line| match &line.result {
        LineResult::Bad(problem) => Some((line.line, problem)),
        _ => None,
    });
    let bad: Vec<_> = bad.collect();
    for (number, problem) in bad.iter().take(SHOWN_PROBLEMS) {
        let (number, problem) = (number.to_string(), words::line_problem(problem, cx));
        let values = [("number", &*number), ("problem", &*problem)];
        let text = i18n::locale(cx).fill("proxies.line.at", &values);
        told.push((text.into(), true));
    }
    if bad.len() > SHOWN_PROBLEMS {
        let more = bad.len() - SHOWN_PROBLEMS;
        told.push((i18n::text_counted("proxies.line.more", more, cx), true));
    }
    told
}

/// What there is to say about files, a line for each thing. Those that were there before are worth
/// a word only when nothing new `has_come`.
fn problem_of(files: &[Read], has_come: bool, cx: &App) -> Option<SharedString> {
    let mut told = Vec::new();
    for (name, lines) in files {
        let problems = match lines {
            Ok(lines) if lines.is_empty() => vec![i18n::text("proxies.file.unreadable", cx)],
            Ok(lines) => {
                let problems = left_out(lines, cx).into_iter();
                let problems = problems.filter(|(_, is_wrong)| *is_wrong || !has_come);
                problems.map(|(text, _)| text).collect()
            }
            Err(error) => vec![window::explain(error, cx)],
        };
        for problem in problems {
            let values = [("name", &**name), ("problem", &*problem)];
            told.push(i18n::locale(cx).fill("proxies.file.at", &values));
        }
    }
    (!told.is_empty()).then(|| told.join("\n").into())
}

impl Render for List {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let count = self.new_ones();
        let is_subscription = self.subscription.is_some();
        let renews = self.renewed_ones() > 0;
        let press = if is_subscription {
            i18n::text("proxies.subs.add", cx)
        } else if count > 0 {
            i18n::text_counted("proxies.add_many", count, cx)
        } else if renews {
            i18n::text("proxies.renew", cx)
        } else {
            i18n::text("proxies.add_none", cx)
        };
        let look = if count > 0 || renews || is_subscription {
            ActionLook::Main
        } else {
            ActionLook::Quiet
        };
        let question = self.question(cx);
        let choosing = cx.entity();
        let files = Action::new(
            "choose-files",
            i18n::text("proxies.file.choose", cx),
            ActionLook::Quiet,
            move |window, cx| {
                choosing.update(cx, |_, cx| Self::choose_files(window, cx));
            },
        )
        .icon(Icon::Folder);
        let about = self.subscription.as_ref().map(|url| {
            let mut told = vec![card::note(i18n::text("proxies.subs.is", cx), cx)];
            if url.scheme() == "http" {
                told.push(card::alert(i18n::text("proxies.subs.open", cx), cx));
            }
            div().flex().flex_col().gap(px(8.)).children(told)
        });
        let left_out = left_out(&self.lines, cx).into_iter();
        let left_out = left_out.map(|(text, is_wrong)| {
            if is_wrong {
                card::trouble(text, cx)
            } else {
                card::words(text, cx)
            }
        });
        let left_out: Vec<_> = left_out.collect();
        let paste = i18n::text("proxies.paste", cx);
        let add = Action::new("add-pasted", press, look, move |window, cx| {
            this.update(cx, |this, cx| this.add(window, cx));
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                card::body("new-proxies-fields")
                    .child(
                        FormRow::new(paste.clone(), TextArea::new(&self.text, paste))
                            .stacked()
                            .problem(self.problem.clone()),
                    )
                    // What has been understood of the text, before a long one pushes it out of
                    // sight.
                    .children(about)
                    .children(question)
                    .children(left_out)
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap(metrics::GAP)
                            .child(files.wide()),
                    )
                    .children(
                        (!is_subscription)
                            .then(|| FormRow::new(i18n::text("proxies.kind", cx), self.kinds(cx))),
                    ),
            )
            .child(card::foot(cx).child(add.wide().busy(self.busy)))
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::ui::testing::Page;

    #[gpui_kit::test]
    fn every_file_that_gave_nothing_is_told_of(cx: &mut TestAppContext) {
        let known = LineResult::Repeated { of_line: 1 };
        let bad = LineResult::Bad(hp_domain::route::LineProblem::Form);
        let files = |results: Vec<LineResult>| {
            let lines = results.into_iter().zip(1..);
            let lines = lines.map(|(result, line)| ImportedLine { line, result });
            vec![
                ("list".to_owned(), Ok(lines.collect())),
                ("empty".to_owned(), Ok(Vec::new())),
            ]
        };
        let files = files(vec![known, bad]);
        let mut page = Page::new(cx);
        page.window.update(|_, cx| {
            let told = |has_come| {
                let text = problem_of(&files, has_come, cx).unwrap();
                text.lines().map(str::to_owned).collect::<Vec<_>>()
            };
            let all = told(false);
            assert_eq!(all.len(), 3, "{all:?}");
            assert!(all[..2].iter().all(|line| line.starts_with("list. ")));
            // When something has come, those that were there before are no news.
            assert_eq!(told(true), all[1..]);
            assert_eq!(problem_of(&[], true, cx), None);
        });
    }
}
