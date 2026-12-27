//! Cookies of a profile (07 §3.9): pasted or read from a file, and saved into one. A closed
//! profile opens aside for a moment, and nobody has to do anything for that.

use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
};
use hp_domain::ProfileId;
use hp_domain::command::cookies::{CookieExport, CookieImport, CookieImportOutput};
use hp_domain::cookie::{CookieFormat, parse_cookies};
use hp_domain::session::SessionState;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog::Contents;
use hp_ui::components::form::{FormRow, TextArea};
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, TextRole, TextStyled as _};

use super::awaited::{self, Awaited, Awaits};
use super::files::Wanted;
use super::profiles::entries::lists;
use super::sounds::{self, Sound};
use super::{Ui, card, files, i18n, transfer};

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
    if transfer::is_busy(window, cx) {
        return;
    }
    let name = lists(cx).profile(id).map(|card| card.name.to_string());
    let name = transfer::file_name(&format!("{} cookies", name.unwrap_or_default()));
    let place = files::choose_place(&format!("{name}.json"), cx);
    window
        .spawn(cx, async move |cx| {
            if let Some(path) = place.await {
                let _ = cx.update(|window, cx| save_to(id, path, window, cx));
            }
        })
        .detach();
}

fn save_to(profile_id: ProfileId, path: PathBuf, window: &mut Window, cx: &mut App) {
    if transfer::is_busy(window, cx) {
        return;
    }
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
    transfer::save_cookies(request, cx, move |done, window, cx| {
        let text = i18n::text_counted("cookies.saved", done.count, cx);
        let show = Some(transfer::show_file(&path, cx));
        toast::show(ToastKind::Info, text, show, window, cx);
    });
}

/// Where the cookies come from.
enum Source {
    Pasted,
    File(PathBuf),
}

struct Load {
    awaited: Awaited,
    id: ProfileId,
    text: Entity<TextareaState>,
    /// How many cookies there are in the text.
    found: usize,
    replace: bool,
    _subscription: Subscription,
}

impl Awaits for Load {
    fn awaited(&mut self) -> &mut Awaited {
        &mut self.awaited
    }
}

fn ask(id: ProfileId, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let load = cx.new(|cx| Load::new(id, window, cx));
    let text = load.read(cx).text.clone();
    awaited::open(&load, Load::title, window, cx);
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
                    this.awaited.forgive();
                    this.found = parse_cookies(&text.read(cx).value()).cookies.len();
                    cx.notify();
                }
            }),
            awaited: Awaited::default(),
            id,
            text,
            found: 0,
            replace: false,
        }
    }

    fn title(&self, cx: &App) -> SharedString {
        let card = lists(cx).profile(self.id);
        let name = card.map_or_default(|card| card.name.to_string());
        i18n::text_with("cookies.title", "name", &name, cx)
    }

    fn choose_file(window: &mut Window, cx: &mut Context<Self>) {
        let chosen = files::choose(Wanted::Files, cx);
        cx.spawn_in(window, async move |this, cx| {
            if let Some(path) = chosen.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.load(Source::File(path), window, cx);
                });
            }
        })
        .detach();
    }

    fn load(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        if !self.awaited.begin() {
            // A file may be dropped here at any moment.
            let text = i18n::text("transfer.busy", cx);
            toast::show(ToastKind::Info, text, None, window, cx);
            return;
        }
        cx.notify();
        let (text, path) = match source {
            Source::Pasted => (Some(self.text.read(cx).value().to_string()), None),
            Source::File(path) => (None, Some(path.display().to_string())),
        };
        let answer = Ui::global(cx).core.call(CookieImport {
            profile_id: self.id,
            text,
            path,
            replace: self.replace,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(done) = awaited::hear(&this, answer, cx).await else {
                return;
            };
            let _ = cx.update(|window, cx| {
                let _ = this.update(cx, |this, cx| this.awaited.close(window, cx));
                tell(&done, window, cx);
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
        let (label, look) = match self.found {
            0 => (i18n::text("cookies.load", cx), ActionLook::Quiet),
            found => {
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
                            .problem(self.awaited.problem()),
                    )
                    .child(div().flex().child(file.wide()))
                    .child(self.replace_row(cx))
                    .child(card::words(hint, cx).text_role(TextRole::Small))
                    .buttons([
                        card::cancel("cookies-cancel", cx),
                        load.busy(self.awaited.is_busy()),
                    ]),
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
    awaited::open(&load, Load::title, window, cx);
}
