//! Cookies of a profile (07 §3.9): pasted or read from a file, and saved into one. A closed
//! profile opens aside for a moment, and nobody has to do anything for that.

use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window,
    div,
};
use hp_domain::ProfileId;
use hp_domain::command::cookies::{CookieExport, CookieImport, CookieImportOutput};
use hp_domain::cookie::{CookieFormat, parse_cookies};
use hp_domain::session::SessionState;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::form::{FormRow, TextArea};
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics};

use super::core_link::send;
use super::profiles::entries::lists;
use super::sounds::{self, Sound};
use super::transfer::{file_name, show_file, usual_folder};
use super::{Ui, card, i18n, window};

/// What to do with the cookies of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Load,
    Save,
}

pub fn run(work: Work, id: ProfileId, window: &mut Window, cx: &mut App) {
    let lists = lists(cx);
    let is_active = lists.session(id).is_some_and(SessionState::is_active);
    // Only the browser of an agent can be asked while it is open.
    if is_active && !lists.holds.contains_key(&id) {
        let text = i18n::text("cookies.close_first", cx);
        toast::show(ToastKind::Info, text, None, window, cx);
        return;
    }
    match work {
        Work::Load => ask(id, window, cx),
        Work::Save => save(id, window, cx),
    }
}

fn save(id: ProfileId, window: &mut Window, cx: &mut App) {
    let name = lists(cx).profile(id).map(|card| card.name.to_string());
    let name = file_name(&format!("{} cookies", name.unwrap_or_default()));
    let place = cx.prompt_for_new_path(&usual_folder(), Some(&format!("{name}.json")));
    window
        .spawn(cx, async move |cx| {
            // No answer: the person has closed the window of Windows.
            let Ok(Ok(Some(path))) = place.await else {
                return;
            };
            let _ = cx.update(|_, cx| save_to(id, path, cx));
        })
        .detach();
}

fn save_to(profile_id: ProfileId, path: PathBuf, cx: &mut App) {
    let is_text = path
        .extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("txt"));
    let request = CookieExport {
        profile_id,
        sites: Vec::new(),
        format: if is_text {
            CookieFormat::Netscape
        } else {
            CookieFormat::Json
        },
        path: Some(path.display().to_string()),
    };
    send(request, cx, move |done, window, cx| {
        let text = i18n::text_counted("cookies.saved", done.count, cx);
        let show = Some(show_file(&path, cx));
        toast::show(ToastKind::Info, text, show, window, cx);
        sounds::play(Sound::Done, cx);
    });
}

/// Where the cookies come from.
enum Source {
    Pasted,
    File(PathBuf),
}

struct Load {
    id: ProfileId,
    text: Entity<TextareaState>,
    /// How many cookies there are in the text.
    found: usize,
    replace: bool,
    is_busy: bool,
    problem: Option<SharedString>,
    /// Its own dialog: another question may have come over it.
    dialog: Option<DialogId>,
    _subscription: Subscription,
}

fn ask(id: ProfileId, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let load = cx.new(|cx| Load::new(id, window, cx));
    let text = load.read(cx).text.clone();
    let name = lists(cx).profile(id).map(|card| card.name.to_string());
    let name = name.unwrap_or_default();
    let shown = load.clone();
    let dialog = window.open_dialog(cx, move |dialog, _, cx| {
        let title = i18n::text_with("cookies.title", "name", &name, cx);
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(shown.clone())
    });
    load.update(cx, |load, _| load.dialog = Some(dialog));
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    text.update(cx, |text, cx| text.focus(window, cx));
}

impl Load {
    fn new(id: ProfileId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            TextArea::state(6, 10, window, cx)
                .placeholder(r#"[{ "name": "sid", "value": "…", "domain": ".example.com" }]"#)
        });
        Self {
            _subscription: cx.subscribe(&text, |this, text, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.problem = None;
                    this.found = parse_cookies(&text.read(cx).value()).cookies.len();
                    cx.notify();
                }
            }),
            id,
            text,
            found: 0,
            replace: false,
            is_busy: false,
            problem: None,
            dialog: None,
        }
    }

    fn choose_file(window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            // No answer: the person has closed the window of Windows.
            let Ok(Ok(Some(files))) = chosen.await else {
                return;
            };
            let Some(path) = files.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.load(Source::File(path), window, cx);
            });
        })
        .detach();
    }

    fn load(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy {
            return;
        }
        let (text, path) = match source {
            Source::Pasted => (Some(self.text.read(cx).value().to_string()), None),
            Source::File(path) => (None, Some(path.display().to_string())),
        };
        self.is_busy = true;
        self.problem = None;
        cx.notify();
        let answer = Ui::global(cx).core.call(CookieImport {
            profile_id: self.id,
            text,
            path,
            replace: self.replace,
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = cx.update(|window, cx| match (this.upgrade(), answer) {
                (this, Ok(done)) => {
                    let dialog = this.and_then(|this| this.read(cx).dialog);
                    if let Some(dialog) = dialog {
                        window.close_dialog_by_id(dialog, cx);
                    }
                    tell(&done, window, cx);
                }
                (Some(this), Err(error)) => this.update(cx, |this, cx| {
                    this.is_busy = false;
                    this.problem = Some(window::explain(&error, cx));
                    cx.notify();
                }),
                // The person has closed the window and does not see it there.
                (None, Err(error)) => {
                    let text = window::explain(&error, cx);
                    toast::show(ToastKind::Error, text, None, window, cx);
                }
            });
        })
        .detach();
    }

    fn replace_row(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let label = i18n::text("cookies.replace", cx);
        CheckRow::new(
            "cookies-replace",
            label,
            self.replace,
            move |is_on, _, cx| {
                this.update(cx, |this, cx| {
                    this.replace = is_on;
                    cx.notify();
                });
            },
        )
    }
}

fn tell(done: &CookieImportOutput, window: &mut Window, cx: &mut App) {
    let mut text = i18n::text_counted("cookies.loaded", done.count, cx).to_string();
    if done.skipped > 0 {
        let skipped = i18n::text_counted("cookies.skipped", done.skipped, cx);
        text = format!("{text} {skipped}");
    }
    toast::show(ToastKind::Info, text, None, window, cx);
    sounds::play(Sound::Done, cx);
}

impl Render for Load {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, look) = match (self.is_busy, self.found) {
            (true, _) => (i18n::text("cookies.loading", cx), ActionLook::Quiet),
            (false, 0) => (i18n::text("cookies.load", cx), ActionLook::Quiet),
            (false, found) => {
                let label = i18n::text_counted("cookies.load_many", found, cx);
                (label, ActionLook::Main)
            }
        };
        let (choosing, loading) = (cx.entity(), cx.entity());
        let file = Action::new(
            "cookies-file",
            i18n::text("cookies.choose_file", cx),
            ActionLook::Quiet,
            move |window, cx| {
                choosing.update(cx, |_, cx| Self::choose_file(window, cx));
            },
        )
        .icon(Icon::Folder);
        let load = Action::new("cookies-load", label, look, move |window, cx| {
            loading.update(cx, |this, cx| {
                if this.found > 0 {
                    this.load(Source::Pasted, window, cx);
                }
            });
        });
        let (name, hint) = (
            i18n::text("cookies.paste", cx),
            i18n::text("cookies.hint", cx),
        );
        div()
            .id("cookies")
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                if let Some(path) = files.paths().first() {
                    this.load(Source::File(Path::to_path_buf(path)), window, cx);
                }
            }))
            .child(
                Contents::new()
                    .child(
                        FormRow::new(name.clone(), TextArea::new(&self.text, name))
                            .stacked()
                            .problem(self.problem.clone()),
                    )
                    .child(div().flex().child(file.wide()))
                    .child(self.replace_row(cx))
                    .child(card::words(hint, cx).text_role(TextRole::Small))
                    .buttons([card::cancel("cookies-cancel", cx), load]),
            )
    }
}

/// The dialog with something in it, for a picture.
#[cfg(feature = "test-support")]
pub fn pretend(id: ProfileId, window: &mut Window, cx: &mut App) {
    let load = cx.new(|cx| Load::new(id, window, cx));
    let text = r#"[{ "name": "sid", "value": "5f0c", "domain": ".shop.example" },
 { "name": "cart", "value": "2", "domain": "shop.example" }]"#;
    load.update(cx, |load, cx| {
        load.text
            .update(cx, |field, cx| field.set_value(text, window, cx));
        load.found = parse_cookies(text).cookies.len();
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let title = i18n::text_with("cookies.title", "name", "Shop 1", cx);
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(load.clone())
    });
}
