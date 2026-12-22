//! Cookies of a profile (07 §3.9): pasted or read from a file, and saved into one. A closed
//! profile opens aside for a moment, and nobody has to do anything for that.

use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window,
    div, px,
};
use hp_domain::ProfileId;
use hp_domain::command::cookies::{CookieExport, CookieImport, CookieImportOutput};
use hp_domain::cookie::{CookieFormat, parse_cookies};
use hp_domain::session::SessionState;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog;
use hp_ui::components::form::{FormRow, TextArea};
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::core_link::send;
use super::profiles::entries::lists;
use super::sounds::{self, Sound};
use super::transfer::{file_name, show_file, usual_folder};
use super::{Ui, i18n, window};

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
    window.open_dialog(cx, move |dialog, _, cx| {
        let title = i18n::text_with("cookies.title", "name", &name, cx);
        dialog::titled(dialog, title, metrics::DIALOG, cx).child(load.clone())
    });
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    text.update(cx, |text, cx| text.focus(window, cx));
}

impl Load {
    fn new(id: ProfileId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(6, 10)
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
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                match answer {
                    Ok(done) => {
                        window.close_dialog(cx);
                        tell(&done, window, cx);
                    }
                    Err(error) => this.problem = Some(window::explain(&error, cx)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn replace_row(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let label = i18n::text("cookies.replace", cx);
        CheckRow::new(
            "cookies-replace",
            label.clone(),
            self.replace,
            move |is_on, _, cx| {
                this.update(cx, |this, cx| {
                    this.replace = is_on;
                    cx.notify();
                });
            },
        )
        .child(div().flex_1().text_role(TextRole::Body).child(label))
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
        let t = tokens(cx);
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
        let name = i18n::text("cookies.paste", cx);
        div()
            .id("cookies")
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                if let Some(path) = files.paths().first() {
                    this.load(Source::File(Path::to_path_buf(path)), window, cx);
                }
            }))
            .border_t_1()
            .border_color(t.line.cell)
            .child(
                FormRow::new(name.clone())
                    .stacked()
                    .problem(self.problem.clone())
                    .child(TextArea::new(&self.text, name)),
            )
            .child(
                div()
                    .h(metrics::FORM_ROW)
                    .border_b_1()
                    .border_color(t.line.cell)
                    .child(file),
            )
            .child(self.replace_row(cx))
            .child(
                div()
                    .px(metrics::CELL)
                    .pb(px(16.))
                    .text_role(TextRole::Small)
                    .text_color(t.text.secondary)
                    .child(i18n::text("cookies.hint", cx)),
            )
            .child(
                div()
                    .flex()
                    .h(metrics::PAGE_BAR)
                    .border_t_1()
                    .border_color(t.line.cell)
                    .child(div().flex_1().child(Action::new(
                        "cookies-cancel",
                        i18n::text("confirm.cancel", cx),
                        ActionLook::Quiet,
                        Window::close_dialog,
                    )))
                    .child(div().flex_1().child(Action::new(
                        "cookies-load",
                        label,
                        look,
                        move |window, cx| {
                            loading.update(cx, |this, cx| {
                                if this.found > 0 {
                                    this.load(Source::Pasted, window, cx);
                                }
                            });
                        },
                    ))),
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
        dialog::titled(dialog, title, metrics::DIALOG, cx).child(load.clone())
    });
}
