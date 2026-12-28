//! The window that adds an extension: a link from a store is pasted here, or a file or a folder
//! is chosen (07 §5.1).

use std::path::Path;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, AsyncApp, Context, Entity, EventEmitter, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use hp_domain::ExtensionId;
use hp_domain::command::extensions::ExtensionAdd;
use hp_domain::error::CommandError;
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::TextField;
use hp_ui::{Icon, metrics};

use crate::ui::card::Refused;
use crate::ui::files::{self, Wanted};
use crate::ui::{Ui, card, i18n, window};

/// Everything that was given is in the library.
pub struct Added(pub Vec<ExtensionId>);

impl EventEmitter<Added> for Add {}
impl EventEmitter<Refused> for Add {}

pub struct Add {
    close: Callback,
    source: Entity<InputState>,
    is_busy: bool,
    /// What was given while something else is being added.
    waiting: Vec<String>,
    problem: Option<SharedString>,
    _changes: Subscription,
}

impl Add {
    pub fn new(close: Callback, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let source = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://chromewebstore.google.com/detail/")
        });
        Self {
            close,
            _changes: cx.subscribe_in(&source, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.problem = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.add(window, cx),
                _ => {}
            }),
            source,
            is_busy: false,
            waiting: Vec::new(),
            problem: None,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.source
            .update(cx, |source, cx| source.focus(window, cx));
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_busy {
            let source = self.source.read(cx).value().to_string();
            self.add_from(vec![source], window, cx);
        }
    }

    /// `sources`: whatever the person has given.
    pub fn add_from(&mut self, sources: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let given = sources.into_iter();
        self.waiting
            .extend(given.filter(|source| !source.trim().is_empty()));
        if self.is_busy || self.waiting.is_empty() {
            return;
        }
        let mut sources = std::mem::take(&mut self.waiting);
        self.is_busy = true;
        self.problem = None;
        cx.notify();
        let ui = Ui::global(cx);
        let (core, store) = (ui.core.clone(), ui.extensions.clone());
        cx.spawn_in(window, async move |this, cx| {
            let (mut added, mut taken, mut refused) = (Vec::new(), Vec::new(), Vec::new());
            while !sources.is_empty() {
                for source in sources {
                    let request = ExtensionAdd {
                        source: source.clone(),
                    };
                    match core.call(request).await {
                        Ok(card) => {
                            added.push(card);
                            taken.push(source);
                        }
                        Err(error) => refused.push((source, error)),
                    }
                }
                let waiting = this.update(cx, |this, _| std::mem::take(&mut this.waiting));
                sources = waiting.unwrap_or_default();
            }
            let is_one = added.len() + refused.len() == 1;
            let ids = added.iter().map(|card| card.id).collect();
            store.update(cx, |store, cx| store.learn(added, cx));
            // It lives as long as the page.
            let heard = this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                // What was written since then stays.
                if taken.contains(&this.source.read(cx).value().to_string()) {
                    this.source
                        .update(cx, |source, cx| source.set_value("", window, cx));
                }
                if refused.is_empty() {
                    cx.emit(Added(ids));
                } else {
                    let problem = problem_of(&refused, is_one, cx);
                    this.problem = Some(problem.clone());
                    cx.emit(Refused(problem));
                }
                cx.notify();
            });
            if heard.is_err() && !refused.is_empty() {
                AsyncApp::update(cx, |cx| {
                    window::tell_error(&problem_of(&refused, is_one, cx), cx);
                });
            }
        })
        .detach();
    }

    fn choose(wanted: Wanted, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = files::choose_many(wanted, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = chosen.await else {
                return;
            };
            let paths = paths.iter().map(|path| path.display().to_string());
            let _ = this.update_in(cx, |this, window, cx| {
                this.add_from(paths.collect(), window, cx);
            });
        })
        .detach();
    }
}

/// Why some of it is not in the library, a line for each. The only thing given needs no name.
fn problem_of(refused: &[(String, CommandError)], is_one: bool, cx: &App) -> SharedString {
    let line = |(source, error): &(String, CommandError)| {
        let problem = window::explain(error, cx);
        if is_one {
            return problem.to_string();
        }
        let name = Path::new(source).file_name().unwrap_or_default();
        let values = [("name", &*name.to_string_lossy()), ("problem", &*problem)];
        i18n::locale(cx).fill("proxies.file.at", &values)
    };
    let lines: Vec<String> = refused.iter().map(line).collect();
    lines.join("\n").into()
}

impl Render for Add {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let is_empty = self.source.read(cx).value().trim().is_empty();
        let choose = |id: &'static str, label: &str, wanted: Wanted| {
            let this = this.clone();
            let press = move |window: &mut Window, cx: &mut App| {
                this.update(cx, |_, cx| Self::choose(wanted, window, cx));
            };
            Action::new(id, i18n::text(label, cx), ActionLook::Quiet, press)
        };
        let look = if is_empty {
            ActionLook::Quiet
        } else {
            ActionLook::Main
        };
        let (label, adding) = (i18n::text("extensions.add_it", cx), cx.entity());
        let add = Action::new("add-it", label, look, move |window, cx| {
            adding.update(cx, |this, cx| this.add(window, cx));
        });
        let title = card::title(i18n::text("extensions.add", cx));
        let file =
            choose("choose-package", "extensions.choose_file", Wanted::Files).icon(Icon::Journal);
        let folder =
            choose("choose-folder", "extensions.choose_folder", Wanted::Folders).icon(Icon::Folder);
        let link = i18n::text("extensions.link", cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(card::head(title, Rc::clone(&self.close), cx))
            .child(
                card::body("add-extension-fields")
                    .child(card::words(i18n::text("extensions.add_hint", cx), cx).pb(px(8.)))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .child(TextField::new(&self.source, link)),
                    )
                    .children(self.problem.clone().map(|text| card::alert(text, cx)))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap(metrics::GAP)
                            .child(file.wide())
                            .child(folder.wide()),
                    ),
            )
            .child(card::foot(cx).child(add.wide().busy(self.is_busy)))
    }
}
