//! Newer versions of the program (07 §8.2): a bar over every page when there is one, and a row
//! in the settings.

use gpui_kit::{
    AnyElement, App, Context, IntoElement as _, ParentElement as _, SharedString, Window,
};
use hp_domain::command::upkeep::{UpdateCancel, UpdateCheck, UpdateInstall, UpdateStatus};
use hp_domain::update::{NeededBy, Release, UpdateProblem, UpdateState};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::banner::Banner;
use hp_ui::components::setting_row::{Note, SettingRow};
use hp_ui::{Icon, Tone};

use super::core_link::{CoreLink, send};
use super::exchange::{self, Reading, Reads};
use super::settings_controls::button;
use super::{Ui, i18n, window};

pub struct UpdatesStore {
    core: CoreLink,
    state: UpdateState,
    reads: Reads,
}

impl UpdatesStore {
    pub fn new(core: CoreLink, cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            core,
            state: UpdateState::Off,
            reads: Reads::of("updates"),
        };
        store.refresh(cx);
        store
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        exchange::read(
            self,
            |this| &mut this.reads,
            |this, _| this.core.call(UpdateStatus {}),
            |this, state, cx| {
                if let Some(state) = state {
                    this.state = state;
                }
                cx.notify();
            },
            Self::refresh,
            cx,
        );
    }

    #[cfg(feature = "test-support")]
    pub fn pretend(&mut self, state: UpdateState, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }
}

fn state(cx: &App) -> &UpdateState {
    &Ui::global(cx).updates.read(cx).state
}

/// Whether this copy of the program ever becomes a newer one.
pub fn is_possible(cx: &App) -> bool {
    *state(cx) != UpdateState::Off
}

fn install(cx: &mut App) {
    send(UpdateInstall {}, cx, |_, _, _| {});
}

fn cancel(skip: bool, cx: &mut App) {
    send(UpdateCancel { skip }, cx, |_, _, _| {});
}

fn about(key: &str, release: &Release, cx: &App) -> SharedString {
    i18n::text_with(key, "version", &release.version, cx)
}

fn waiting(release: &Release, needed_by: Option<NeededBy>, cx: &App) -> SharedString {
    let key = match needed_by {
        Some(NeededBy::Browsers) => "updates.waiting.browsers",
        Some(NeededBy::Work) => "updates.waiting.work",
        Some(NeededBy::Agents) => "updates.waiting.agents",
        Some(NeededBy::Another) => "updates.waiting.another",
        None => "updates.restarting",
    };
    about(key, release, cx)
}

fn explain(problem: UpdateProblem, cx: &App) -> SharedString {
    let key = match problem {
        UpdateProblem::Network => "network",
        UpdateProblem::Proxy => "proxy",
        UpdateProblem::Signature => "signature",
        UpdateProblem::Damaged => "damaged",
        UpdateProblem::NoPackage => "no_package",
        UpdateProblem::Disk => "disk",
    };
    i18n::text(&format!("updates.problem.{key}"), cx)
}

/// Tells about a newer version for as long as something is to be decided or waited for.
pub fn bar(cx: &App) -> Option<Banner> {
    let press = |id: &'static str, key: &str, run: fn(&mut App)| {
        Action::new(id, i18n::text(key, cx), ActionLook::Quiet, move |_, cx| {
            run(cx);
        })
        .small()
    };
    let banner = |text| Banner::new("update", text).calm(Icon::Up);
    Some(match state(cx) {
        UpdateState::Available { release } => banner(about("updates.available", release, cx))
            .child(press("update-notes", "updates.notes", show_notes))
            .child(press("update-skip", "updates.skip", |cx| cancel(true, cx)))
            .child(press("update-install", "updates.install", install)),
        UpdateState::Downloading { release } => banner(about("updates.downloading", release, cx))
            .child(press("update-cancel", "confirm.cancel", |cx| {
                cancel(false, cx);
            })),
        UpdateState::Waiting { release, needed_by } => banner(waiting(release, *needed_by, cx))
            .child(press("update-cancel", "confirm.cancel", |cx| {
                cancel(false, cx);
            })),
        UpdateState::Failed {
            problem,
            release: Some(_),
        } => Banner::new("update", explain(*problem, cx))
            .child(press("update-skip", "updates.skip", |cx| cancel(true, cx)))
            .child(press("update-again", "updates.again", install)),
        UpdateState::Off
        | UpdateState::Unknown
        | UpdateState::Checking
        | UpdateState::Fresh { .. }
        | UpdateState::Failed { release: None, .. } => return None,
    })
}

fn show_notes(cx: &mut App) {
    if let UpdateState::Available { release } = state(cx) {
        let notes = release.notes.clone();
        // The list is signed, and still nothing but a page of the web is opened.
        if notes.starts_with("https://") {
            cx.open_url(&notes);
        }
    }
}

/// The version of the program in the settings, and whether it is the newest.
pub fn row(title: SharedString, cx: &App) -> AnyElement {
    let version = Ui::global(cx).env.full_version();
    let row = SettingRow::new(Icon::Info, Tone::Lilac, title);
    let told = |text: SharedString| Note::Data(format!("{version}\n{text}").into());
    let check = || {
        button("check-updates", "updates.check", cx, |_, cx| {
            send(UpdateCheck {}, cx, |_, _, _| {});
        })
    };
    let reading = Ui::global(cx).updates.read(cx).reads.reading();
    if let Reading::Failed {
        why,
        is_tried_again,
    } = reading
    {
        let again = |_: &mut Window, cx: &mut App| {
            let updates = Ui::global(cx).updates.clone();
            updates.update(cx, UpdatesStore::refresh);
        };
        return row
            .note(Some(Note::Problem(window::explain(why, cx))))
            .child(button("updates-again", "profiles.try_again", cx, again).busy(*is_tried_again))
            .into_any_element();
    }
    match state(cx) {
        UpdateState::Off => row.note(Some(Note::Data(version.into()))),
        UpdateState::Unknown => row.note(Some(Note::Data(version.into()))).child(check()),
        UpdateState::Checking => row.note(Some(told(i18n::text("updates.checking", cx)))),
        UpdateState::Fresh { .. } => row
            .note(Some(told(i18n::text("updates.fresh", cx))))
            .child(check()),
        UpdateState::Failed { problem, .. } => row
            .note(Some(Note::Problem(explain(*problem, cx))))
            .child(check()),
        UpdateState::Available { release } => row
            .note(Some(told(about("updates.available", release, cx))))
            .child(button("settings-update", "updates.install", cx, |_, cx| {
                install(cx);
            })),
        UpdateState::Downloading { release } => {
            row.note(Some(told(about("updates.downloading", release, cx))))
        }
        UpdateState::Waiting { release, needed_by } => {
            row.note(Some(told(waiting(release, *needed_by, cx))))
        }
    }
    .into_any_element()
}
