//! What is in a file with profiles, and which of them to take in.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px,
};
use hp_domain::ProfileId;
use hp_domain::command::transfer::{
    EXTENSION, FileContents, FileProfile, ProfileImport, ProfileImportLook, ProfileImportOutput,
};
use hp_domain::error::CommandError;
use hp_domain::route::Password;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::{Kind, run};
use crate::ui::password_fields::{PasswordEvent, PasswordFields};
use crate::ui::profiles::engine_name;
use crate::ui::{Ui, i18n, window};

enum State {
    /// The file is being read. With a password that takes a second or two.
    Reading,
    Locked,
    Known(FileContents),
    /// Nothing can be done with it.
    Useless(SharedString),
}

struct Import {
    path: PathBuf,
    password: Password,
    fields: Entity<PasswordFields>,
    state: State,
    chosen: HashSet<ProfileId>,
    problem: Option<SharedString>,
    _subscription: Subscription,
}

/// Whether the file could be one with profiles, by its name.
pub fn is_ours(path: &Path) -> bool {
    let ending = path.extension();
    ending.is_some_and(|ending| ending.eq_ignore_ascii_case(EXTENSION))
}

/// Lets the person choose a file and shows what is in it.
pub fn choose_file(window: &mut Window, cx: &mut App) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    window
        .spawn(cx, async move |cx| {
            // No answer: the person has closed the window of Windows.
            let Ok(Ok(Some(files))) = chosen.await else {
                return;
            };
            let Some(path) = files.into_iter().next() else {
                return;
            };
            let _ = cx.update(|window, cx| open(path, window, cx));
        })
        .detach();
}

pub fn open(path: PathBuf, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let import = cx.new(|cx| Import::new(path, window, cx));
    show(&import, window, cx);
    import.update(cx, |import, cx| import.look(window, cx));
}

fn show(import: &Entity<Import>, window: &mut Window, cx: &mut App) {
    let import = import.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let title = i18n::text("transfer.import.title", cx);
        dialog::titled(dialog, title, metrics::DIALOG, cx).child(import.clone())
    });
}

impl Import {
    fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fields = cx.new(|cx| PasswordFields::new(&["password.password"], window, cx));
        let subscription =
            cx.subscribe_in(&fields, window, |this, _, event, window, cx| match event {
                PasswordEvent::Changed => {
                    this.problem = None;
                    cx.notify();
                }
                PasswordEvent::Done => this.unlock(window, cx),
            });
        Self {
            path,
            password: Password::default(),
            fields,
            state: State::Reading,
            chosen: HashSet::new(),
            problem: None,
            _subscription: subscription,
        }
    }

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Locked) {
            return;
        }
        let password = self.fields.read(cx).read(0, cx);
        if password.is_empty() {
            self.problem = Some(i18n::text("password.empty", cx));
            cx.notify();
            return;
        }
        self.password = password;
        self.look(window, cx);
    }

    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state = State::Reading;
        cx.notify();
        let answer = Ui::global(cx).core.call(ProfileImportLook {
            path: self.path.display().to_string(),
            password: self.password.clone(),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| this.take(answer, window, cx));
        })
        .detach();
    }

    fn take(
        &mut self,
        answer: Result<FileContents, CommandError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok(contents) if contents.is_locked => self.ask_again(window, cx),
            Ok(contents) => {
                let new = contents.profiles.iter().filter(|profile| !profile.is_here);
                self.chosen = new.map(|profile| profile.id).collect();
                self.state = State::Known(contents);
            }
            // Only the password can be wrong once it has been given.
            Err(error) if !self.password.is_empty() => {
                self.problem = Some(window::explain(&error, cx));
                self.ask_again(window, cx);
            }
            Err(error) => self.state = State::Useless(window::explain(&error, cx)),
        }
        cx.notify();
    }

    fn ask_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state = State::Locked;
        self.fields.update(cx, |fields, cx| {
            fields.clear(0, window, cx);
            fields.focus(0, window, cx);
        });
    }

    fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chosen.is_empty() {
            return;
        }
        let request = ProfileImport {
            path: self.path.display().to_string(),
            password: self.password.clone(),
            profile_ids: self.chosen.iter().copied().collect(),
        };
        window.close_dialog(cx);
        let count = self.chosen.len();
        let tell = |done: ProfileImportOutput, window: &mut Window, cx: &mut App| {
            let text = i18n::text_counted("transfer.imported", done.profile_ids.len(), cx);
            toast::show(ToastKind::Info, text, None, window, cx);
        };
        cx.defer(move |cx| run(Kind::Import, count, request, cx, tell));
    }

    fn profile(&self, ix: usize, profile: &FileProfile, cx: &mut Context<Self>) -> CheckRow {
        let t = tokens(cx);
        let (this, id) = (cx.entity(), profile.id);
        let about = if profile.is_here {
            i18n::text("transfer.import.is_here", cx)
        } else if let Some(engine) = &profile.engine {
            engine_name(engine)
        } else {
            i18n::text("transfer.import.sealed", cx)
        };
        let name: SharedString = profile.name.to_string().into();
        CheckRow::new(
            ("file-profile", ix),
            name.clone(),
            self.chosen.contains(&id),
            move |is_on, _, cx| {
                this.update(cx, |this, cx| {
                    if is_on {
                        this.chosen.insert(id);
                    } else {
                        this.chosen.remove(&id);
                    }
                    cx.notify();
                });
            },
        )
        .enabled(!profile.is_here)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_role(TextRole::Body)
                .child(name),
        )
        .child(
            div()
                .flex_none()
                .text_role(TextRole::Small)
                .text_color(t.text.secondary)
                .child(about),
        )
    }

    /// What comes along with the profiles, and what does not.
    fn besides(contents: &FileContents, cx: &App) -> Vec<SharedString> {
        let mut lines = Vec::new();
        if contents.new_routes > 0 {
            let key = "transfer.import.routes";
            lines.push(i18n::text_counted(key, contents.new_routes, cx));
        }
        if !contents.new_extensions.is_empty() {
            let names = contents.new_extensions.join(", ");
            let key = "transfer.import.extensions";
            lines.push(i18n::text_with(key, "names", &names, cx));
        }
        if contents.profiles.iter().any(|profile| !profile.has_data) {
            lines.push(i18n::text("transfer.import.no_data", cx));
        }
        lines
    }

    fn content(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let line = |text: SharedString| {
            div()
                .px(metrics::CELL)
                .py(px(14.))
                .border_t_1()
                .border_color(t.line.cell)
                .text_role(TextRole::Body)
                .text_color(t.text.secondary)
                .child(text)
        };
        match &self.state {
            State::Reading => line(i18n::text("transfer.import.reading", cx)).into_any_element(),
            State::Useless(problem) => line(problem.clone())
                .text_color(t.signal.fg)
                .into_any_element(),
            State::Locked => self.fields.clone().into_any_element(),
            State::Known(contents) => {
                let profiles = contents.profiles.iter().enumerate();
                let rows: Vec<_> = profiles
                    .map(|(ix, profile)| self.profile(ix, profile, cx))
                    .collect();
                let besides = Self::besides(contents, cx);
                div()
                    .child(
                        div()
                            .id("file-profiles")
                            .max_h(px(320.))
                            .overflow_y_scroll()
                            .border_t_1()
                            .border_color(t.line.cell)
                            .children(rows),
                    )
                    .children(besides.into_iter().map(line))
                    .into_any_element()
            }
        }
    }

    fn main_action(&self, cx: &mut Context<Self>) -> Option<Action> {
        let this = cx.entity();
        match &self.state {
            State::Locked => Some(Action::new(
                "import-unlock",
                i18n::text("transfer.import.unlock", cx),
                ActionLook::Main,
                move |window, cx| this.update(cx, |this, cx| this.unlock(window, cx)),
            )),
            State::Known(_) => {
                let count = self.chosen.len();
                let (label, look) = if count == 0 {
                    (i18n::text("transfer.import.nothing", cx), ActionLook::Quiet)
                } else {
                    let label = i18n::text_counted("transfer.import.add", count, cx);
                    (label, ActionLook::Main)
                };
                Some(Action::new("import-add", label, look, move |window, cx| {
                    this.update(cx, |this, cx| this.begin(window, cx));
                }))
            }
            State::Reading | State::Useless(_) => None,
        }
    }
}

impl Render for Import {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let problem = self.problem.clone().map(|text| {
            div()
                .px(metrics::CELL)
                .py(px(14.))
                .text_role(TextRole::Body)
                .text_color(t.signal.fg)
                .child(text)
        });
        div().child(self.content(cx)).children(problem).child(
            div()
                .flex()
                .h(metrics::PAGE_BAR)
                .border_t_1()
                .border_color(t.line.cell)
                .child(div().flex_1().child(Action::new(
                    "import-cancel",
                    i18n::text("confirm.cancel", cx),
                    ActionLook::Quiet,
                    Window::close_dialog,
                )))
                .children(
                    self.main_action(cx)
                        .map(|action| div().flex_1().child(action)),
                ),
        )
    }
}

/// A file with a few profiles for a picture; `None`: one that has a password.
#[cfg(feature = "test-support")]
pub fn pretend(contents: Option<FileContents>, window: &mut Window, cx: &mut App) {
    let import = cx.new(|cx| Import::new(PathBuf::from("shops.hiddenpool"), window, cx));
    show(&import, window, cx);
    import.update(cx, |import, cx| match contents {
        Some(contents) => import.take(Ok(contents), window, cx),
        None => import.ask_again(window, cx),
    });
}
