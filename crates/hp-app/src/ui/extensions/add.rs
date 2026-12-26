//! The window that adds an extension: a link from a store is pasted here, or a file or a folder
//! is chosen (07 §5.1).

use std::path::Path;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use hp_domain::ExtensionId;
use hp_domain::command::extensions::ExtensionAdd;
use hp_domain::error::CommandError;
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::TextField;
use hp_ui::{Icon, metrics};

use crate::ui::{Ui, card, i18n, window};

/// Everything that was given is in the library.
pub struct Added(pub Vec<ExtensionId>);

impl EventEmitter<Added> for Add {}

pub struct Add {
    close: Callback,
    source: Entity<InputState>,
    is_busy: bool,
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
            _changes: cx.subscribe(&source, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    this.problem = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.add(cx),
                _ => {}
            }),
            source,
            is_busy: false,
            problem: None,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.source
            .update(cx, |source, cx| source.focus(window, cx));
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let source = self.source.read(cx).value().to_string();
        self.add_from(vec![source], cx);
    }

    /// `sources`: whatever the person has given.
    pub fn add_from(&mut self, mut sources: Vec<String>, cx: &mut Context<Self>) {
        sources.retain(|source| !source.trim().is_empty());
        if self.is_busy || sources.is_empty() {
            return;
        }
        self.is_busy = true;
        self.problem = None;
        cx.notify();
        let ui = Ui::global(cx);
        let (core, store) = (ui.core.clone(), ui.extensions.clone());
        cx.spawn(async move |this, cx| {
            let (mut added, mut refused) = (Vec::new(), Vec::new());
            let is_one = sources.len() == 1;
            for source in sources {
                let request = ExtensionAdd {
                    source: source.clone(),
                };
                match core.call(request).await {
                    Ok(card) => added.push(card),
                    Err(error) => refused.push((source, error)),
                }
            }
            let ids = added.iter().map(|card| card.id).collect();
            store.update(cx, |store, cx| store.learn(added, cx));
            // It lives as long as the page.
            let _ = this.update(cx, |this, cx| {
                this.is_busy = false;
                if refused.is_empty() {
                    cx.emit(Added(ids));
                } else {
                    this.problem = Some(problem_of(&refused, is_one, cx));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        self.source
            .update(cx, |source, cx| source.set_value("", window, cx));
    }

    fn choose(folders: bool, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let paths = paths.iter().map(|path| path.display().to_string());
            let _ = this.update(cx, |this, cx| this.add_from(paths.collect(), cx));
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
        let choose = |id: &'static str, label: &str, folders: bool| {
            let this = this.clone();
            let press = move |_: &mut Window, cx: &mut App| {
                this.update(cx, |_, cx| Self::choose(folders, cx));
            };
            Action::new(id, i18n::text(label, cx), ActionLook::Quiet, press)
        };
        let (label, look) = match (self.is_busy, is_empty) {
            (true, _) => ("extensions.adding", ActionLook::Quiet),
            (false, true) => ("extensions.add_it", ActionLook::Quiet),
            (false, false) => ("extensions.add_it", ActionLook::Main),
        };
        let adding = cx.entity();
        let add = Action::new("add-it", i18n::text(label, cx), look, move |_, cx| {
            adding.update(cx, Self::add);
        });
        let title = card::title(i18n::text("extensions.add", cx));
        let file = choose("choose-package", "extensions.choose_file", false).icon(Icon::Journal);
        let folder = choose("choose-folder", "extensions.choose_folder", true).icon(Icon::Folder);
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
            .child(card::foot(cx).child(add.wide()))
    }
}
