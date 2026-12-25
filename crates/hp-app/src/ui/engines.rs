//! The section "Browsers" (07 §6): which versions there are, and getting them.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div,
};
use hp_domain::command::engines::{
    EngineCancel, EngineCheck, EngineInstall, EngineList, EnginePause, EngineRemove,
};
use hp_domain::command::{Command, Request};
use hp_domain::engine::{EngineState, EngineVersion, InstallProblem};
use hp_domain::profile::{EngineId, ProfileCard};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog;
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::components::setting_row::{Note, SettingRow};
use hp_ui::components::tile::Tile;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, LogoPicture, Tone, metrics, tokens};

use super::card::words;
use super::confirm::{self, Question};
use super::core_link::{self, CoreLink, Turns};
use super::format::share;
use super::page_head::page_head;
use super::profiles::{engine_logo, engine_name};
use super::section::Section;
use super::{Ui, i18n};

/// The versions as the core has them. Lives as long as the program.
pub struct EnginesStore {
    core: CoreLink,
    versions: Vec<EngineVersion>,
    turns: Turns,
}

/// Work with a version came to a good end; the key of what to say.
pub struct Finished {
    name: SharedString,
    key: &'static str,
}

impl EventEmitter<Finished> for EnginesStore {}

impl EnginesStore {
    pub fn new(core: CoreLink, cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            core,
            versions: Vec::new(),
            turns: Turns::default(),
        };
        store.refresh(cx);
        store
    }

    /// Reads everything again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.turns.begin() {
            return;
        }
        let answer = self.core.call(EngineList {});
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            // The store lives as long as the program; there is nobody to tell after its end.
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(versions) => this.take(versions, cx),
                    Err(error) => tracing::error!(%error, "cannot read the browsers"),
                }
                if this.turns.end() {
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn take(&mut self, versions: Vec<EngineVersion>, cx: &mut Context<Self>) {
        for new in &versions {
            let old = self
                .versions
                .iter()
                .find(|old| old.engine == new.engine && old.version == new.version);
            let key = match (old.map(|old| old.state), new.state) {
                (Some(EngineState::Unpacking { .. }), EngineState::Installed) => "engines.ready",
                (Some(EngineState::Checking), EngineState::Installed) => "engines.checked",
                _ => continue,
            };
            cx.emit(Finished {
                name: name(new),
                key,
            });
        }
        self.versions = versions;
        cx.notify();
    }
}

/// Shows every state there is, for pictures.
#[cfg(feature = "test-support")]
pub fn pretend(cx: &mut App) {
    const MB: u64 = 1_000_000;
    let states = [
        EngineState::Installed,
        EngineState::Downloading { done: 612 * MB },
        EngineState::Paused { done: 97 * MB },
        EngineState::Unpacking { done: 1900 * MB },
        EngineState::Failed(InstallProblem::Network),
        EngineState::Failed(InstallProblem::Damaged),
        EngineState::Available,
    ];
    let store = Ui::global(cx).engines.clone();
    store.update(cx, |store, cx| {
        let known = store.versions.clone();
        let versions = states.into_iter().enumerate().zip(known.iter().cycle());
        store.versions = versions
            .map(|((ix, state), known)| EngineVersion {
                version: format!("{}-{ix}", known.version),
                download_size: 1328 * MB,
                installed_size: 2599 * MB,
                profiles: ix * 7,
                state,
                ..known.clone()
            })
            .collect();
        cx.notify();
    });
}

/// Something has happened to this browser, for pictures and tests.
#[cfg(feature = "test-support")]
pub fn pretend_state(engine: &EngineId, state: EngineState, cx: &mut App) {
    let store = Ui::global(cx).engines.clone();
    store.update(cx, |store, cx| {
        let mut versions = store.versions.iter_mut();
        if let Some(version) = versions.find(|version| version.engine == *engine) {
            version.state = state;
        }
        cx.notify();
    });
}

/// `Camoucat 159`: the part of the version people know.
fn name(version: &EngineVersion) -> SharedString {
    let major = version
        .browser_version
        .split('.')
        .next()
        .unwrap_or_default();
    let name = match engine_logo(&version.engine) {
        // The name everybody knows; who has built it is in the second line.
        Some(_) => engine_name(&version.engine),
        None => version.name.clone().into(),
    };
    format!("{name} {major}").into()
}

/// Sends a request; the page follows by itself.
fn send<R: Request + Into<Command>>(request: R, cx: &mut App) {
    core_link::send(request, cx, |_, _, _| {});
}

pub struct EnginesScreen {
    store: Entity<EnginesStore>,
    _subscriptions: [Subscription; 2],
}

impl EnginesScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).engines.clone();
        Self {
            _subscriptions: [
                cx.observe(&store, |_, _, cx| cx.notify()),
                cx.subscribe_in(&store, window, |_, _, done: &Finished, window, cx| {
                    let text = i18n::text_with(done.key, "name", &done.name, cx);
                    toast::show(ToastKind::Info, text, None, window, cx);
                }),
            ],
            store,
        }
    }
}

fn install(version: &EngineVersion) -> EngineInstall {
    EngineInstall {
        engine: version.engine.clone(),
        version: version.version.clone(),
    }
}

/// Begins the first download. The archive of Camoucat needs a word before it.
fn download(version: &EngineVersion, window: &mut Window, cx: &mut App) {
    if version.engine == EngineId::CAMOUCAT {
        offer(version.clone(), None, |_, _, _| {}, window, cx);
    } else {
        send(install(version), cx);
    }
}

/// The browsers these profiles cannot open without and nobody is bringing.
pub fn missing_for(cards: &[&ProfileCard], cx: &App) -> Vec<EngineVersion> {
    let is_wanted = |version: &&EngineVersion| {
        version.state.is_missing() && cards.iter().any(|card| version.is_of(card))
    };
    let versions = &Ui::global(cx).engines.read(cx).versions;
    versions.iter().filter(is_wanted).cloned().collect()
}

/// What to know before a missing browser is downloaded, or why it is only halfway here.
fn about_download(version: &EngineVersion, cx: &App) -> Vec<SharedString> {
    if version.state != EngineState::Available {
        return vec![tell(version, cx)];
    }
    let sized = |key: &str, size: u64| i18n::text_with(key, "size", &i18n::file_size(size, cx), cx);
    let mut about = vec![sized("missing_browser.size", version.download_size)];
    if version.engine == EngineId::CAMOUCAT {
        about.push(sized("engines.ask_fonts", version.installed_size));
    }
    about
}

/// Asks whether to download a missing browser or to go on with it. `why` tells what it is
/// wanted for; `then` hears whether it is on its way now.
pub fn offer(
    version: EngineVersion,
    why: Option<SharedString>,
    then: impl Fn(bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let then = Rc::new(then);
    window.open_dialog(cx, move |dialog, _, cx| {
        let about = about_download(&version, cx).into_iter().chain(why.clone());
        let later = {
            let then = Rc::clone(&then);
            let label = i18n::text("missing_browser.later", cx);
            Action::new(
                "browser-later",
                label,
                ActionLook::Quiet,
                move |window, cx| {
                    window.close_dialog(cx);
                    then(false, window, cx);
                },
            )
        };
        let yes = {
            let (then, request) = (Rc::clone(&then), install(&version));
            let label = match version.state {
                EngineState::Paused { .. } => "engines.go_on",
                EngineState::Failed(_) => "engines.again",
                _ => "engines.ask_yes",
            };
            let label = i18n::text(label, cx);
            Action::new("browser-yes", label, ActionLook::Main, move |window, cx| {
                window.close_dialog(cx);
                let then = Rc::clone(&then);
                core_link::send(request.clone(), cx, move |_, window, cx| {
                    then(true, window, cx);
                });
            })
        };
        let title = i18n::text_with("engines.ask", "name", &name(&version), cx);
        let about = about.map(|line| words(line, cx));
        dialog::titled(dialog, title, metrics::WINDOW, cx)
            .child(div().flex().flex_col().gap(metrics::GAP).children(about))
            .child(dialog::foot().child(later.wide()).child(yes.wide()))
    });
}

fn ask_to_remove(version: &EngineVersion, window: &mut Window, cx: &mut App) {
    let size = i18n::file_size(version.installed_size, cx);
    let question = Question {
        title: i18n::text_with("engines.remove_title", "name", &name(version), cx),
        text: i18n::text_with("engines.remove_text", "size", &size, cx),
        yes: i18n::text("engines.remove", cx),
    };
    let request = EngineRemove {
        engine: version.engine.clone(),
        version: version.version.clone(),
    };
    let run = move |_: &mut Window, cx: &mut App| send(request.clone(), cx);
    confirm::ask(question, run, window, cx);
}

/// What can be done with an installed version.
fn installed_entries(version: &EngineVersion) -> Entries {
    let version = version.clone();
    std::rc::Rc::new(move |cx| {
        let (source, removed) = (version.source_url.clone(), version.clone());
        let check = EngineCheck {
            engine: version.engine.clone(),
            version: version.version.clone(),
        };
        vec![
            MenuEntry::item(i18n::text("engines.check", cx), move |_, cx| {
                send(check.clone(), cx);
            })
            .icon(Icon::Check),
            MenuEntry::item(i18n::text("engines.source", cx), move |_, cx| {
                cx.open_url(&source);
            })
            .icon(Icon::Site),
            MenuEntry::separator(),
            MenuEntry::item(i18n::text("engines.remove", cx), move |window, cx| {
                ask_to_remove(&removed, window, cx);
            })
            .icon(Icon::Bin)
            .danger()
            .enabled(version.profiles == 0),
        ]
    })
}

/// Without a `version` it is the one new profiles get.
fn find<'a>(engine: &EngineId, version: Option<&str>, cx: &'a App) -> Option<&'a EngineVersion> {
    let versions = &Ui::global(cx).engines.read(cx).versions;
    let mut of_engine = versions.iter().filter(|known| known.engine == *engine);
    of_engine.find(|known| match version {
        Some(version) => known.version == version,
        None => known.recommended,
    })
}

/// The version of Chromium or Firefox inside.
pub fn browser_version(engine: &EngineId, version: Option<&str>, cx: &App) -> Option<String> {
    find(engine, version, cx).map(|known| known.browser_version.clone())
}

/// Whether new profiles would open at once.
pub fn is_installed(engine: &EngineId, cx: &App) -> bool {
    find(engine, None, cx).is_some_and(|version| version.state == EngineState::Installed)
}

/// What new profiles would have to wait for: a download still to begin, or how far it is.
pub fn waits_for(engine: &EngineId, cx: &App) -> Option<SharedString> {
    let version = find(engine, None, cx)?;
    if version.state.is_missing() {
        let size = i18n::file_size(version.download_size, cx);
        return Some(i18n::text_with("missing_browser.short", "size", &size, cx));
    }
    tell_work(version, cx)
}

/// How far the browser of the profile is.
pub fn progress_for(card: &ProfileCard, cx: &App) -> Option<SharedString> {
    let version = find(&card.engine, Some(&card.engine_version), cx)?;
    tell_work(version, cx)
}

pub fn explain(problem: InstallProblem, cx: &App) -> SharedString {
    let key = match problem {
        InstallProblem::Network => "engines.problem.network",
        InstallProblem::Proxy => "engines.problem.proxy",
        InstallProblem::Refused => "engines.problem.refused",
        InstallProblem::WrongFile => "engines.problem.wrong_file",
        InstallProblem::NoSpace { needed } => {
            let size = i18n::file_size(needed, cx);
            return i18n::text_with("engines.problem.no_space", "size", &size, cx);
        }
        InstallProblem::Disk => "engines.problem.disk",
        InstallProblem::Damaged => "engines.problem.damaged",
    };
    i18n::text(key, cx)
}

/// What there is to say about a version.
fn tell(version: &EngineVersion, cx: &App) -> SharedString {
    let of_total = |key: &str, done: u64| {
        let done = i18n::file_size(done, cx);
        let total = i18n::file_size(version.download_size, cx);
        let values = [("done", &*done), ("total", &*total)];
        SharedString::from(i18n::locale(cx).fill(key, &values))
    };
    match version.state {
        EngineState::Available => {
            let values = [("name", &*version.name), ("browser", &*version.based_on)];
            i18n::locale(cx).fill("engines.based_on", &values).into()
        }
        EngineState::Queued => i18n::text("engines.queued", cx),
        EngineState::Downloading { done } => of_total("engines.downloading", done),
        EngineState::Paused { done } => of_total("engines.paused", done),
        EngineState::Checking => i18n::text("engines.checking", cx),
        EngineState::Unpacking { .. } => i18n::text("engines.unpacking", cx),
        EngineState::Installed => {
            let profiles = i18n::text_counted("engines.profiles", version.profiles, cx);
            let size = i18n::file_size(version.installed_size, cx);
            let values = [
                ("name", &*version.name),
                ("profiles", &*profiles),
                ("size", &*size),
            ];
            i18n::locale(cx).fill("engines.installed", &values).into()
        }
        EngineState::Failed(problem) => explain(problem, cx),
    }
}

fn tell_work(version: &EngineVersion, cx: &App) -> Option<SharedString> {
    version.state.is_busy().then(|| tell(version, cx))
}

/// The second line of a version.
fn note(version: &EngineVersion, cx: &App) -> Note {
    let text = tell(version, cx);
    match version.state {
        EngineState::Failed(_) => Note::Problem(text),
        _ => Note::Plain(text),
    }
}

pub fn progress(version: &EngineVersion) -> Option<f32> {
    match version.state {
        EngineState::Downloading { done } | EngineState::Paused { done } => {
            Some(share(done, version.download_size))
        }
        EngineState::Unpacking { done } => Some(share(done, version.installed_size)),
        _ => None,
    }
}

/// The buttons at the end of a row, the main one first.
fn controls(version: &EngineVersion, only_choice: bool, cx: &App) -> Vec<AnyElement> {
    let id = |what: &str| SharedString::from(format!("{what}-{}", version.version));
    let look = if only_choice {
        ActionLook::Main
    } else {
        ActionLook::Quiet
    };
    let go_on = |key: &str| {
        let request = install(version);
        Action::new(id("install"), i18n::text(key, cx), look, move |_, cx| {
            send(request.clone(), cx);
        })
        .into_any_element()
    };
    let cancel = || {
        let request = EngineCancel {
            engine: version.engine.clone(),
            version: version.version.clone(),
        };
        let name = i18n::text("engines.cancel", cx);
        IconButton::new(id("cancel"), Icon::Close, name, move |_, cx| {
            send(request.clone(), cx);
        })
        .into_any_element()
    };
    match version.state {
        EngineState::Available => {
            let size = i18n::file_size(version.download_size, cx);
            let label = i18n::text_with("engines.download", "size", &size, cx);
            let version = version.clone();
            let press = move |window: &mut Window, cx: &mut App| download(&version, window, cx);
            vec![Action::new(id("download"), label, look, press).into_any_element()]
        }
        EngineState::Downloading { .. } => {
            let request = EnginePause {
                engine: version.engine.clone(),
                version: version.version.clone(),
            };
            let label = i18n::text("engines.pause", cx);
            let pause = Action::new(id("pause"), label, ActionLook::Quiet, move |_, cx| {
                send(request.clone(), cx);
            });
            vec![pause.into_any_element(), cancel()]
        }
        EngineState::Queued => vec![cancel()],
        EngineState::Paused { .. } => vec![go_on("engines.go_on"), cancel()],
        EngineState::Failed(InstallProblem::Damaged) => vec![go_on("engines.repair")],
        EngineState::Failed(_) => vec![go_on("engines.again"), cancel()],
        EngineState::Checking | EngineState::Unpacking { .. } => Vec::new(),
        EngineState::Installed => {
            let name = i18n::text("engines.more", cx);
            vec![
                MenuButton::icon(id("more"), name, Icon::More, installed_entries(version))
                    .into_any_element(),
            ]
        }
    }
}

impl Render for EnginesScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let versions = self.store.read(cx).versions.clone();
        // Nothing works without a browser, and nothing here is on its way yet.
        let nothing_yet = !versions.is_empty()
            && versions
                .iter()
                .all(|version| version.state == EngineState::Available);
        let rows = versions.iter().enumerate().map(|(ix, version)| {
            let logo = engine_logo(&version.engine)
                .map(|logo| LogoPicture::new(logo, metrics::TILE).into_any_element());
            let sign =
                logo.unwrap_or_else(|| Tile::new(Icon::Globe, Tone::Mint).into_any_element());
            SettingRow::with_sign(sign, name(version))
                .note(Some(note(version, cx)))
                .progress(progress(version))
                .children(controls(version, nothing_yet && ix == 0, cx))
        });
        let about = nothing_yet.then(|| i18n::text("engines.none", cx));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(metrics::GAP)
            .child(page_head(Section::Engines, about, cx))
            .child(
                div()
                    .id("engines")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .p(metrics::ISLAND_SPACE)
                            .rounded(metrics::RADIUS_ISLAND)
                            .bg(t.bg.island)
                            .children(rows),
                    ),
            )
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use super::*;

    #[test]
    fn a_share_stays_between_nothing_and_everything() {
        assert!((share(50, 200) - 0.25).abs() < f32::EPSILON);
        assert!((share(300, 200) - 1.).abs() < f32::EPSILON);
        assert!(share(0, 0).abs() < f32::EPSILON);
    }
}
