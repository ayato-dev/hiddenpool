//! Many proxies at once: whatever a provider has given is pasted here, one proxy a line, or
//! comes as files.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription, Task,
    Window, div, px,
};
use hp_domain::command::routes::{ImportedLine, LineResult, Reading, RouteImport};
use hp_domain::command::subscriptions::SubscriptionAdd;
use hp_domain::error::CommandError;
use hp_domain::profile::RouteName;
use hp_domain::route::{ConfProblem, Password, Protocol, is_conf};
use hp_domain::subscription::address_of;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::{FormRow, TextArea};
use hp_ui::components::menu::MenuButton;
use hp_ui::{Icon, metrics};

use super::{Added, read_text};
use crate::ui::profiles::chosen;
use crate::ui::proxies::{entries, words};
use crate::ui::{Ui, card, i18n, window};
use url::Url;

/// The list is read this long after the last letter.
const TYPING: Duration = Duration::from_millis(150);
/// Bad lines shown one by one; the rest are only counted.
const SHOWN_PROBLEMS: usize = 6;
enum FileProblem {
    Unreadable,
    Bad(ConfProblem),
    Refused(CommandError),
}

pub struct List {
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

impl EventEmitter<Added> for List {}

impl List {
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
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            // No answer: the person has closed the window of Windows.
            if let Ok(Ok(Some(files))) = chosen.await {
                let _ = this.update_in(cx, |this, window, cx| this.take_files(files, window, cx));
            }
        })
        .detach();
    }

    /// Adds what is in the files at once: there is nothing in them to look at first.
    pub fn take_files(&mut self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.problem = None;
        let core = Ui::global(cx).core.clone();
        let protocol = self.protocol.clone();
        cx.spawn_in(window, async move |this, cx| {
            let (mut added, mut problems) = (Vec::new(), Vec::new());
            for file in files {
                let path = file.clone();
                let text = cx.background_spawn(async move { read_text(&path) }).await;
                let name = file.file_stem().unwrap_or_default().to_string_lossy();
                let Some(text) = text else {
                    problems.push((name.into_owned(), FileProblem::Unreadable));
                    continue;
                };
                let request = RouteImport {
                    name_prefix: is_conf(&text).then(|| RouteName::new(&name).ok()).flatten(),
                    text: Password::new(text),
                    protocol: Some(protocol.clone()),
                    unclear: Some(Reading::AddressFirst),
                    dry_run: false,
                };
                match core.call(request).await {
                    Ok(done) => {
                        for line in done.lines {
                            match line.result {
                                LineResult::New { route_id, .. } => added.extend(route_id),
                                LineResult::BadFile(problem) => {
                                    problems.push((name.to_string(), FileProblem::Bad(problem)));
                                }
                                _ => {}
                            }
                        }
                    }
                    Err(error) => {
                        problems.push((name.into_owned(), FileProblem::Refused(error)));
                    }
                }
            }
            let _ = this.update_in(cx, |this, _, cx| {
                this.busy = false;
                this.problem = problems.first().map(|(name, problem)| {
                    let problem = match problem {
                        FileProblem::Unreadable => i18n::text("proxies.file.unreadable", cx),
                        FileProblem::Bad(problem) => words::file_problem(problem, cx),
                        FileProblem::Refused(error) => window::explain(error, cx),
                    };
                    let values = [("name", &**name), ("problem", &*problem)];
                    i18n::locale(cx).fill("proxies.file.at", &values).into()
                });
                if !added.is_empty() {
                    cx.emit(Added::Proxies(added));
                }
                cx.notify();
            });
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
        if self.subscription(cx).is_some() {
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

    /// The address of a subscription, when nothing else is pasted.
    fn subscription(&self, cx: &App) -> Option<Url> {
        address_of(&self.text.read(cx).value())
    }

    fn subscribe(&mut self, url: &Url, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        let request = SubscriptionAdd {
            url: Password::new(url.to_string()),
            name: None,
        };
        let answer = Ui::global(cx).core.call(request);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match answer {
                    Ok(_) => {
                        this.text
                            .update(cx, |text, cx| text.set_value("", window, cx));
                        cx.emit(Added::Subscription);
                    }
                    Err(error) => this.problem = Some(window::explain(&error, cx)),
                }
                cx.notify();
            });
        })
        .detach();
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
        if self.busy {
            return;
        }
        if let Some(url) = self.subscription(cx) {
            self.subscribe(&url, window, cx);
            return;
        }
        if self.new_ones() == 0 {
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
                        cx.emit(Added::Proxies(added.collect()));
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
        MenuButton::new("new-proxy-kind", title, chosen(name, None), entries)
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
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(card::words(name, cx))
                .child(div().flex().child(choices))
                .into_any_element(),
        )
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
            lines.push(card::words(text, cx).into_any_element());
        }
        let file = self.lines.iter().find_map(|line| match &line.result {
            LineResult::BadFile(problem) => Some(words::file_problem(problem, cx)),
            _ => None,
        });
        lines.extend(file.map(|text| card::trouble(text, cx).into_any_element()));
        let bad = self.lines.iter().filter_map(|line| match &line.result {
            LineResult::Bad(problem) => Some((line.line, problem)),
            _ => None,
        });
        let bad: Vec<_> = bad.collect();
        for (number, problem) in bad.iter().take(SHOWN_PROBLEMS) {
            let (number, problem) = (number.to_string(), words::line_problem(problem, cx));
            let values = [("number", &*number), ("problem", &*problem)];
            let text = i18n::locale(cx).fill("proxies.line.at", &values);
            lines.push(card::trouble(text, cx).into_any_element());
        }
        if bad.len() > SHOWN_PROBLEMS {
            let more = bad.len() - SHOWN_PROBLEMS;
            let text = i18n::text_counted("proxies.line.more", more, cx);
            lines.push(card::trouble(text, cx).into_any_element());
        }
        lines
    }
}

impl Render for List {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let count = self.new_ones();
        let subscription = self.subscription(cx);
        let is_subscription = subscription.is_some();
        let press = if self.busy {
            i18n::text("proxies.adding", cx)
        } else if is_subscription {
            i18n::text("proxies.subs.add", cx)
        } else if count == 0 {
            i18n::text("proxies.add_none", cx)
        } else {
            i18n::text_counted("proxies.add_many", count, cx)
        };
        let look = if self.busy || count == 0 && !is_subscription {
            ActionLook::Quiet
        } else {
            ActionLook::Main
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
        let about = subscription.map(|url| {
            let mut told = vec![card::note(i18n::text("proxies.subs.is", cx), cx)];
            if url.scheme() == "http" {
                told.push(card::alert(i18n::text("proxies.subs.open", cx), cx));
            }
            div().flex().flex_col().gap(px(8.)).children(told)
        });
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
                        FormRow::new(paste.clone())
                            .stacked()
                            .problem(self.problem.clone())
                            .child(TextArea::new(&self.text, paste)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap(metrics::GAP)
                            .child(files.wide()),
                    )
                    .children(about)
                    .children((!is_subscription).then(|| {
                        FormRow::new(i18n::text("proxies.kind", cx)).child(self.kinds(cx))
                    }))
                    .children(question)
                    .children(self.left_out(cx)),
            )
            .child(card::foot().child(add.wide()))
    }
}
