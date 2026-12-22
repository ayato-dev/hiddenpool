//! The panel that adds an extension: a link from a store is pasted here, or a file or a folder
//! is chosen (07 §5.1).

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use hp_domain::ExtensionId;
use hp_domain::command::extensions::ExtensionAdd;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::TextField;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use crate::ui::{Ui, i18n, window};

/// The extension is in the library.
pub struct Added(pub ExtensionId);

impl EventEmitter<Added> for Add {}

pub struct Add {
    source: Entity<InputState>,
    is_busy: bool,
    problem: Option<SharedString>,
    _changes: Subscription,
}

impl Add {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let source = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://chromewebstore.google.com/detail/")
        });
        Self {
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
        self.add_from(source, cx);
    }

    /// `source`: whatever the person has given.
    pub fn add_from(&mut self, source: String, cx: &mut Context<Self>) {
        if self.is_busy || source.trim().is_empty() {
            return;
        }
        self.is_busy = true;
        self.problem = None;
        cx.notify();
        let added = Ui::global(cx).core.call(ExtensionAdd { source });
        cx.spawn(async move |this, cx| {
            let added = added.await;
            // The panel lives as long as the window.
            let _ = this.update(cx, |this, cx| {
                this.is_busy = false;
                match added {
                    Ok(card) => cx.emit(Added(card.id)),
                    Err(error) => this.problem = Some(window::explain(&error, cx)),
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
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.add_from(path.display().to_string(), cx));
        })
        .detach();
    }
}

impl Render for Add {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let this = cx.entity();
        let is_empty = self.source.read(cx).value().trim().is_empty();
        let choose = |id: &'static str, label: &str, folders: bool| {
            let this = this.clone();
            let press = move |_: &mut Window, cx: &mut gpui_kit::App| {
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
        let text = |text: SharedString, color| {
            div()
                .px(metrics::CELL)
                .py(px(16.))
                .border_b_1()
                .border_color(t.line.cell)
                .text_role(TextRole::Body)
                .text_color(color)
                .child(text)
        };
        let row = || {
            div()
                .flex_none()
                .h(metrics::FORM_ROW)
                .border_b_1()
                .border_color(t.line.cell)
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .px(metrics::CELL)
                    .py(px(20.))
                    .border_b_1()
                    .border_color(t.line.cell)
                    .text_role(TextRole::Panel)
                    .child(i18n::text("extensions.add", cx)),
            )
            .child(text(
                i18n::text("extensions.add_hint", cx),
                t.text.secondary,
            ))
            .child(row().px(px(12.)).child(TextField::new(
                &self.source,
                i18n::text("extensions.link", cx),
            )))
            .children(
                self.problem
                    .clone()
                    .map(|problem| text(problem, t.signal.fg)),
            )
            .child(
                row()
                    .flex()
                    .child(
                        div().flex_1().child(
                            choose("choose-package", "extensions.choose_file", false)
                                .icon(Icon::Journal),
                        ),
                    )
                    .child(div().w(px(1.)).bg(t.line.cell))
                    .child(
                        div().flex_1().child(
                            choose("choose-folder", "extensions.choose_folder", true)
                                .icon(Icon::Folder),
                        ),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex_none()
                    .h(metrics::PAGE_BAR)
                    .border_t_1()
                    .border_color(t.line.cell)
                    .child(add),
            )
    }
}
