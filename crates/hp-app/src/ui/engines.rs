//! The section "Browsers" (07 §6): which versions there are, and getting them.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
};
use hp_domain::ProfileId;
use hp_domain::command::engines::{
    EngineCancel, EngineCheck, EngineInstall, EngineList, EnginePause, EngineRemove,
};
use hp_domain::command::profiles::ProfileUpdateBrowser;
use hp_domain::command::{Command, Request};
use hp_domain::engine::{EngineState, EngineVersion, InstallProblem};
use hp_domain::profile::{EngineId, ProfileCard, VersionId};
use hp_domain::session::SessionState;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::components::setting_row::{Note, SettingRow};
use hp_ui::components::tile::Tile;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, LogoPicture, Tone, metrics};

use super::card::words;
use super::confirm::{self, Question};
use super::core_link::{self, CoreLink};
use super::exchange::{self, Reads};
use super::format::share;
use super::list_page::low_island;
use super::page_head::page_head;
use super::profiles::{engine_logo, engine_name};
use super::section::Section;
use super::{Ui, i18n};

/// The versions as the core has them. Lives as long as the program.
pub struct EnginesStore {
    core: CoreLink,
    versions: Vec<EngineVersion>,
    reads: Reads,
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
            reads: Reads::of("browsers"),
        };
        store.refresh(cx);
        store
    }

    /// Reads everything again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        exchange::read(
            self,
            |this| &mut this.reads,
            |this, _| this.core.call(EngineList {}),
            |this, versions, cx| {
                if let Some(versions) = versions {
                    this.take(versions, cx);
                }
                cx.notify();
            },
            Self::refresh,
            cx,
        );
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
    }
}

#[cfg(feature = "test-support")]
const MB: u64 = 1_000_000;

/// Shows every state there is, for pictures.
#[cfg(feature = "test-support")]
pub fn pretend(cx: &mut App) {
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
            .filter_map(|((ix, state), known)| {
                Some(EngineVersion {
                    version: format!("{}-{ix}", known.version).try_into().ok()?,
                    download_size: 1328 * MB,
                    installed_size: 2599 * MB,
                    profiles: ix * 7,
                    state,
                    ..known.clone()
                })
            })
            .collect();
        cx.notify();
    });
}

/// There is a newer version of every browser, and it is like this, for pictures.
#[cfg(feature = "test-support")]
pub fn pretend_older(state: EngineState, cx: &mut App) {
    let store = Ui::global(cx).engines.clone();
    store.update(cx, |store, cx| {
        let old = std::mem::take(&mut store.versions).into_iter().map(|old| {
            let newer = VersionId::try_from(format!("999.{}", old.version)).ok();
            EngineVersion {
                recommended: false,
                newer,
                profiles: 12,
                installed_size: 2599 * MB,
                state: EngineState::Installed,
                ..old
            }
        });
        let old: Vec<EngineVersion> = old.collect();
        let new = old.iter().filter_map(|old| {
            Some(EngineVersion {
                version: old.newer.clone()?,
                browser_version: "160.0".to_owned(),
                recommended: true,
                newer: None,
                profiles: 3,
                state,
                ..old.clone()
            })
        });
        store.versions = new.chain(old.iter().cloned()).collect();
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
        let contents = Contents::new().children(about).buttons([later, yes]);
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(contents)
    });
}

/// The version these profiles can go on to: the newest one of the same browser.
fn newer<'a>(version: &EngineVersion, cx: &'a App) -> Option<&'a EngineVersion> {
    find(&version.engine, Some(version.newer.as_ref()?), cx)
}

/// The newest versions for those of the profiles that have an older one, and whose each is.
fn newer_for<'a, 'b>(
    cards: impl Iterator<Item = &'b ProfileCard>,
    cx: &'a App,
) -> Vec<(&'a EngineVersion, Vec<ProfileId>)> {
    let mut wanted: Vec<(&EngineVersion, Vec<ProfileId>)> = Vec::new();
    for card in cards {
        let version = card.engine_version.as_ref();
        let own = version.and_then(|version| find(&card.engine, Some(version), cx));
        let Some(new) = own.and_then(|own| newer(own, cx)) else {
            continue;
        };
        match wanted.iter_mut().find(|(known, _)| *known == new) {
            Some((_, ids)) => ids.push(card.id),
            None => wanted.push((new, vec![card.id])),
        }
    }
    wanted
}

fn label_of_update(versions: &[&EngineVersion], cx: &App) -> SharedString {
    let names: Vec<SharedString> = versions.iter().map(|version| name(version)).collect();
    i18n::text_with("engines.update", "name", &names.join(", "), cx)
}

/// What the update of these profiles is called. `None`: there is nothing newer for them.
pub fn update_label<'a>(
    cards: impl Iterator<Item = &'a ProfileCard>,
    cx: &App,
) -> Option<SharedString> {
    let versions: Vec<_> = newer_for(cards, cx)
        .into_iter()
        .map(|(new, _)| new)
        .collect();
    (!versions.is_empty()).then(|| label_of_update(&versions, cx))
}

/// Asks whether the profiles are to go on to the newest version of their browser. There is one
/// question for each browser, and whoever says no is asked nothing more.
pub fn update(profile_ids: &[ProfileId], window: &mut Window, cx: &mut App) {
    let lists = Ui::global(cx).profiles.read(cx).lists();
    let card = |id: &ProfileId| lists.profile(*id).or_else(|| lists.bin.card(*id));
    let cards: Vec<&ProfileCard> = profile_ids.iter().filter_map(card).collect();
    let locked = cards.iter().filter(|card| card.is_locked()).count();
    let wanted = newer_for(cards.into_iter(), cx).into_iter();
    let wanted = wanted.map(|(new, ids)| (new.clone(), ids)).collect();
    ask_to_update(wanted, locked, window, cx);
}

fn ask_to_update(
    mut wanted: Vec<(EngineVersion, Vec<ProfileId>)>,
    locked: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let Some((version, profile_ids)) = wanted.pop() else {
        return;
    };
    let is_here = version.state == EngineState::Installed;
    let count = profile_ids.len();
    let after = i18n::text_counted("missing_browser.updates", count, cx);
    let lists = Ui::global(cx).profiles.read(cx).lists();
    let is_open = |id: &ProfileId| lists.session(*id).is_some_and(SessionState::is_active);
    let open = profile_ids.iter().any(is_open);
    let left = i18n::number(locked, cx);
    let about: Vec<SharedString> = [
        (!is_here).then_some(after),
        Some(i18n::text("engines.update_final", cx)),
        open.then(|| i18n::text("engines.update_open", cx)),
        (locked > 0).then(|| i18n::text_with("engines.update_locked", "count", &left, cx)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let about = about.join(" ").into();
    let go = move |window: &mut Window, cx: &mut App| {
        let request = ProfileUpdateBrowser {
            profile_ids: profile_ids.clone(),
        };
        core_link::send(request, cx, |told, window, cx| {
            if told.updated > 0 {
                let text = i18n::text_counted("engines.updated", told.updated, cx);
                toast::show(ToastKind::Info, text, None, window, cx);
            }
        });
        let wanted = wanted.clone();
        // The next window cannot open while this one is still there.
        window.defer(cx, move |window, cx| {
            ask_to_update(wanted, locked, window, cx);
        });
    };
    if version.state.is_missing() {
        let then = move |is_coming: bool, window: &mut Window, cx: &mut App| {
            if is_coming {
                go(window, cx);
            }
        };
        offer(version, Some(about), then, window, cx);
        return;
    }
    let profiles = i18n::text_counted("engines.profiles", count, cx);
    let values = [("profiles", &*profiles), ("name", &*name(&version))];
    let question = Question {
        title: i18n::locale(cx)
            .fill("engines.update_title", &values)
            .into(),
        text: about,
        yes: i18n::text("engines.update_yes", cx),
    };
    confirm::ask(question, go, window, cx);
}

/// Every profile of this version that is in sight, and those of which nobody can tell.
fn update_all(version: &EngineVersion, window: &mut Window, cx: &mut App) {
    let lists = Ui::global(cx).profiles.read(cx).lists();
    let cards = lists.profiles.iter().chain(lists.bin.iter());
    let wanted = cards.filter(|card| card.is_locked() || version.is_of(card));
    let ids: Vec<ProfileId> = wanted.map(|card| card.id).collect();
    update(&ids, window, cx);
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
fn find<'a>(
    engine: &EngineId,
    version: Option<&VersionId>,
    cx: &'a App,
) -> Option<&'a EngineVersion> {
    let versions = &Ui::global(cx).engines.read(cx).versions;
    let mut of_engine = versions.iter().filter(|known| known.engine == *engine);
    of_engine.find(|known| match version {
        Some(version) => known.version == *version,
        None => known.recommended,
    })
}

/// The version of Chromium or Firefox inside.
pub fn browser_version(engine: &EngineId, version: Option<&VersionId>, cx: &App) -> Option<String> {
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
    let version = find(&card.engine, card.engine_version.as_ref(), cx)?;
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
        InstallProblem::InUse => "engines.problem.in_use",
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
            let newer = newer(version, cx).filter(|_| version.profiles > 0);
            let update = newer.map(|newer| {
                let (label, version) = (label_of_update(&[newer], cx), version.clone());
                let press = move |window: &mut Window, cx: &mut App| {
                    update_all(&version, window, cx);
                };
                Action::new(id("update"), label, look, press).into_any_element()
            });
            let name = i18n::text("engines.more", cx);
            let more = MenuButton::icon(id("more"), name, Icon::More, installed_entries(version));
            update
                .into_iter()
                .chain([more.into_any_element()])
                .collect()
        }
    }
}

impl Render for EnginesScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let versions = &store.versions;
        let read_again = self.store.clone();
        let read_again = move |cx: &mut App| read_again.update(cx, EnginesStore::refresh);
        let reading = store.reads.reading();
        let instead = reading.instead("engines.failed", read_again, cx);
        let instead = instead.filter(|_| versions.is_empty());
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
            let row = SettingRow::with_sign(sign, name(version))
                .note(Some(note(version, cx)))
                .progress(progress(version))
                .children(controls(version, nothing_yet && ix == 0, cx));
            // Two builds of one version of a browser are called the same.
            div()
                .id(SharedString::from(version.version.to_string()))
                .child(row)
        });
        let about = nothing_yet.then(|| i18n::text("engines.none", cx));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(metrics::GAP)
            .child(page_head(Section::Engines, about, cx))
            .child(instead.unwrap_or_else(|| low_island("engines", rows, cx).into_any_element()))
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
