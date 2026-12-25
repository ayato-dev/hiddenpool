//! Questions before a profile goes online (07 §12): without its browser, without a proxy, or
//! with a fingerprint that tells of another place than the proxy does.

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, IntoElement, ParentElement as _, Styled as _, Window,
    div, px,
};
use hp_domain::command::profiles::{ProfilePatch, ProfileUpdate};
use hp_domain::command::sessions::{ProfileLaunch, ProfileReroute};
use hp_domain::engine::EngineVersion;
use hp_domain::identity::{ComputerChange, ScreenSize};
use hp_domain::profile::ProfileCard;
use hp_domain::session::{Difference, GeoQuestion, LaunchProblem, OnMismatch, SessionState};
use hp_domain::settings::DirectPolicy;
use hp_domain::{ProfileId, RouteId};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog;
use hp_ui::components::form::FormRow;
use hp_ui::{TextRole, TextStyled as _, metrics};

use super::{entries, fingerprint, password, send};
use crate::ui::card::{cancel, words};
use crate::ui::confirm::{self, Question};
use crate::ui::proxies::{self, pick};
use crate::ui::settings_store::SettingsStore;
use crate::ui::{engines, i18n, window};

/// Opens the profiles; asks first about browsers that are not here and about those that would
/// show this computer to sites.
pub fn launch(profile_ids: Vec<ProfileId>, cx: &mut App) {
    let lists = entries::lists(cx);
    let is_locked = |id: &&ProfileId| lists.profile(**id).is_some_and(ProfileCard::is_locked);
    let locked: Vec<ProfileId> = profile_ids.iter().filter(is_locked).copied().collect();
    if !locked.is_empty() {
        cx.defer(|cx| {
            window::with_window(cx, |window, cx| {
                password::unlock_and_launch(locked, profile_ids, window, cx);
            });
        });
        return;
    }
    let cards: Vec<&ProfileCard> = profile_ids
        .iter()
        .filter_map(|id| lists.profile(*id))
        .collect();
    let missing = engines::missing_for(&cards, cx);
    ask_about_browsers(profile_ids, missing, cx);
}

/// One question for each browser, however many profiles need it. Those whose browser is not
/// going to come stay closed.
fn ask_about_browsers(profile_ids: Vec<ProfileId>, mut missing: Vec<EngineVersion>, cx: &mut App) {
    let Some(version) = missing.pop() else {
        ask_about_way(profile_ids, cx);
        return;
    };
    // Whoever has pressed something holds the window until the press is over.
    cx.defer(|cx| {
        window::with_window(cx, |window, cx| {
            let lists = entries::lists(cx);
            let needs = |id: &ProfileId| lists.profile(*id).is_some_and(|card| version.is_of(card));
            let (waiting, others): (Vec<_>, Vec<_>) = profile_ids.iter().copied().partition(needs);
            let why = i18n::text_counted("missing_browser.opens", waiting.len(), cx);
            let then = move |is_coming: bool, _: &mut Window, cx: &mut App| {
                let ids = if is_coming { &profile_ids } else { &others };
                ask_about_browsers(ids.clone(), missing.clone(), cx);
            };
            engines::offer(version, Some(why), then, window, cx);
        });
    });
}

/// Without a proxy sites see this computer.
fn ask_about_way(profile_ids: Vec<ProfileId>, cx: &mut App) {
    if profile_ids.is_empty() {
        return;
    }
    let asks = SettingsStore::db(cx).launch_direct_policy == DirectPolicy::Ask;
    let lists = entries::lists(cx);
    let open = |id: &ProfileId| lists.session(*id).is_some_and(SessionState::is_active);
    let bare = profile_ids.iter().filter(|id| !open(id)).filter(|id| {
        let card = lists.profile(**id);
        card.is_some_and(|card| card.route_id == RouteId::DIRECT && !card.skip_direct_prompt)
    });
    let bare: Vec<ProfileId> = bare.copied().collect();
    if asks && !bare.is_empty() {
        // Whoever has pressed something holds the window until the press is over.
        cx.defer(|cx| {
            window::with_window(cx, |window, cx| {
                ask_about_direct(profile_ids, bare, window, cx);
            });
        });
        return;
    }
    go(profile_ids, OnMismatch::Ask, false, cx);
}

fn go(profile_ids: Vec<ProfileId>, on_geo_mismatch: OnMismatch, allow_direct: bool, cx: &mut App) {
    let on_computer_change = OnMismatch::Ask;
    let request = ProfileLaunch {
        profile_ids,
        on_geo_mismatch,
        on_computer_change,
        allow_direct,
        ..ProfileLaunch::default()
    };
    send(request, cx, |_, _, _| {});
}

/// The answers at the bottom of a question. The best one is the last.
fn answers(answers: Vec<Action>) -> impl IntoElement {
    dialog::foot().children(answers.into_iter().map(Action::wide))
}

/// The rows of what has changed, one below the other.
fn rows(rows: Vec<AnyElement>) -> impl IntoElement {
    div().flex().flex_col().pt(px(6.)).children(rows)
}

fn ask_about_direct(all: Vec<ProfileId>, bare: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    let never_again: Entity<bool> = cx.new(|_| false);
    window.open_dialog(cx, move |dialog, _, cx| {
        let title = i18n::text_counted("gate.direct.title", bare.len(), cx);
        let choose = {
            let bare = bare.clone();
            let label = i18n::text("gate.direct.choose", cx);
            Action::new("gate-choose", label, ActionLook::Main, move |window, cx| {
                window.close_dialog(cx);
                let bare = bare.clone();
                // The next dialog cannot open while this one is still there.
                window.defer(cx, move |window, cx| {
                    pick::open(None, give(bare), window, cx);
                });
            })
        };
        let yes = {
            let (all, bare, never_again) = (all.clone(), bare.clone(), never_again.clone());
            let label = i18n::text("gate.direct.yes", cx);
            Action::new(
                "gate-direct",
                label,
                ActionLook::Quiet,
                move |window, cx| {
                    window.close_dialog(cx);
                    if *never_again.read(cx) {
                        for profile_id in bare.clone() {
                            let patch = ProfilePatch {
                                skip_direct_prompt: Some(true),
                                ..ProfilePatch::default()
                            };
                            send(ProfileUpdate { profile_id, patch }, cx, |_, _, _| {});
                        }
                    }
                    go(all.clone(), OnMismatch::Ask, true, cx);
                },
            )
        };
        let toggled = never_again.clone();
        let label = i18n::text_counted("gate.direct.never_again", bare.len(), cx);
        let change = move |is_on: bool, window: &mut Window, cx: &mut App| {
            toggled.update(cx, |on, _| *on = is_on);
            window.refresh();
        };
        let remember = CheckRow::new(
            "gate-never-again",
            label.clone(),
            *never_again.read(cx),
            change,
        )
        .child(div().text_role(TextRole::Body).child(label));
        dialog::titled(dialog, title, metrics::WINDOW, cx)
            .child(words(i18n::text("gate.direct.text", cx), cx))
            .child(div().mx(px(-14.)).child(remember))
            .child(answers(vec![cancel("gate-cancel", cx), yes, choose]))
    });
}

/// Gives the picked proxies to the profiles.
pub fn give(profile_ids: Vec<ProfileId>) -> impl Fn(Vec<RouteId>, &mut Window, &mut App) {
    move |route_ids, window, cx| {
        offer_now(&profile_ids, &route_ids, window, cx);
        let request = hp_domain::command::routes::RouteDistribute {
            profile_ids: profile_ids.clone(),
            route_ids,
        };
        send(request, cx, |_, _, _| {});
    }
}

/// A browser that is open goes on through the proxy it has opened with. The person may want the
/// new one at once.
pub fn offer_now(ids: &[ProfileId], routes: &[RouteId], window: &mut Window, cx: &mut App) {
    let &[route_id] = routes else { return };
    let lists = entries::lists(cx);
    let is_open = |id: &ProfileId| matches!(lists.session(*id), Some(SessionState::Running { .. }));
    let profile_ids: Vec<ProfileId> = ids.iter().copied().filter(is_open).collect();
    if profile_ids.is_empty() {
        return;
    }
    // One window cannot open while the other is still there.
    window.defer(cx, move |window, cx| {
        window.open_dialog(cx, move |dialog, _, cx| {
            let text = |key: &str| i18n::text(key, cx);
            let request = ProfileReroute {
                profile_ids: profile_ids.clone(),
                route_id,
                only_now: false,
            };
            let later = Action::new(
                "proxy-later",
                text("broken.next_time"),
                ActionLook::Quiet,
                gpui_kit::component::WindowExt::close_dialog,
            );
            let now = Action::new(
                "proxy-now",
                text("broken.now"),
                ActionLook::Main,
                move |window, cx| {
                    window.close_dialog(cx);
                    send(request.clone(), cx, |_, _, _| {});
                },
            );
            dialog::titled(dialog, text("broken.now_title"), metrics::WINDOW, cx)
                .child(words(text("broken.now_text"), cx))
                .child(dialog::foot().child(later.wide()).child(now.wide()))
        });
    });
}

/// The question a profile did not open with.
pub fn question_of(state: Option<&SessionState>) -> Option<&GeoQuestion> {
    match state {
        Some(SessionState::Failed(LaunchProblem::Geo(question))) => Some(question),
        _ => None,
    }
}

/// Asks about whatever has kept these profiles from opening.
pub fn ask(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    let lists = entries::lists(cx);
    let has_foreign = |id: &ProfileId| foreign_of(lists.session(*id)).is_some();
    let foreign: Vec<ProfileId> = ids.iter().copied().filter(has_foreign).collect();
    if !foreign.is_empty() {
        ask_about_foreign(foreign, window, cx);
        return;
    }
    let has_changed = |id: &ProfileId| changes_of(lists.session(*id)).is_some();
    let changed: Vec<ProfileId> = ids.iter().copied().filter(has_changed).collect();
    if changed.is_empty() {
        ask_about_place(ids, window, cx);
    } else {
        ask_about_computer(changed, window, cx);
    }
}

/// Whether the profile waits for a word of the person.
pub fn is_asked(state: Option<&SessionState>) -> bool {
    question_of(state).is_some() || changes_of(state).is_some() || foreign_of(state).is_some()
}

fn changes_of(state: Option<&SessionState>) -> Option<&Vec<ComputerChange>> {
    match state {
        Some(SessionState::Failed(LaunchProblem::Computer { changes })) => Some(changes),
        _ => None,
    }
}

fn foreign_of(state: Option<&SessionState>) -> Option<&Vec<String>> {
    match state {
        Some(SessionState::Failed(LaunchProblem::ForeignExtensions { names })) => Some(names),
        _ => None,
    }
}

/// The person has put an extension into the browser that may lead it past its proxy.
fn ask_about_foreign(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    let lists = entries::lists(cx);
    let names = ids.iter().filter_map(|id| foreign_of(lists.session(*id)));
    let mut names: Vec<String> = names.flatten().cloned().collect();
    names.sort_unstable();
    names.dedup();
    let names = names.join(", ");
    let question = Question {
        title: i18n::text_with("gate.foreign.title", "names", &names, cx),
        text: i18n::text("gate.foreign.text", cx),
        yes: i18n::text("gate.foreign.yes", cx),
    };
    let remove = move |_: &mut Window, cx: &mut App| {
        let request = ProfileLaunch {
            profile_ids: ids.clone(),
            remove_foreign: true,
            allow_direct: true,
            ..ProfileLaunch::default()
        };
        send(request, cx, |_, _, _| {});
    };
    confirm::ask(question, remove, window, cx);
}

/// What the fingerprint promises and this computer does not have: sites would find out.
fn ask_about_computer(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    window.open_dialog(cx, move |dialog, _, cx| {
        let changes = match ids[..] {
            [id] => changes_of(entries::lists(cx).session(id)).cloned(),
            _ => None,
        };
        let changed: Vec<_> = changes
            .iter()
            .flatten()
            .map(|change| change_row(change, cx))
            .collect();
        let ids = ids.clone();
        let fit = Action::new(
            "gate-fit-computer",
            i18n::text("gate.place.fit", cx),
            ActionLook::Main,
            move |window, cx| {
                window.close_dialog(cx);
                let request = ProfileLaunch {
                    profile_ids: ids.clone(),
                    on_computer_change: OnMismatch::Fit,
                    allow_direct: true,
                    ..ProfileLaunch::default()
                };
                send(request, cx, |_, _, _| {});
            },
        );
        let title = i18n::text("gate.computer.title", cx);
        dialog::titled(dialog, title, metrics::WINDOW, cx)
            .child(words(i18n::text("gate.computer.text", cx), cx))
            .child(rows(changed))
            .child(answers(vec![cancel("gate-cancel", cx), fit]))
    });
}

fn change_row(change: &ComputerChange, cx: &App) -> AnyElement {
    let (key, own, wanted) = match change {
        ComputerChange::Cores { own, real } => ("cpu", own.to_string(), real.to_string()),
        ComputerChange::Memory { own, real } => ("memory", own.to_string(), real.to_string()),
        ComputerChange::Screen { own, real } => {
            let size = |screen: &ScreenSize| format!("{} × {}", screen.width, screen.height);
            ("screen", size(own), size(real))
        }
        ComputerChange::System { own, real } => {
            let name = |os| fingerprint::system(os).to_string();
            ("system", name(own), name(real))
        }
    };
    let values = [("own", &*own), ("wanted", &*wanted)];
    let text = i18n::locale(cx).fill("gate.place.change", &values);
    let name = i18n::text(&format!("profiles.fingerprint.{key}"), cx);
    FormRow::told(name, text).into_any_element()
}

/// Asks what to do with profiles whose fingerprint tells of another place.
pub fn ask_about_place(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    if ids.is_empty() || window.has_active_dialog(cx) {
        return;
    }
    window.open_dialog(cx, move |dialog, _, cx| {
        let lists = entries::lists(cx);
        let single = match ids[..] {
            [id] => question_of(lists.session(id)).zip(lists.profile(id)),
            _ => None,
        };
        let title = match single {
            Some((_, card)) => i18n::text_with("gate.place.title", "name", card.name.as_str(), cx),
            None => i18n::text_counted("gate.place.title_many", ids.len(), cx),
        };
        let about = match single.and_then(|(question, _)| question.place.as_ref()) {
            Some(place) => {
                let is_direct = single.is_some_and(|(_, card)| card.route_id == RouteId::DIRECT);
                let text = if is_direct {
                    "gate.place.text_here"
                } else {
                    "gate.place.text"
                };
                i18n::text_with(text, "place", &proxies::words::place(place, cx), cx)
            }
            None if single.is_some() => i18n::text("gate.place.text_direct", cx),
            None => i18n::text("gate.place.text_many", cx),
        };
        let differs = single.map_or_default(|(question, _)| differences(question, cx));
        let answer = |id: &'static str, key: &str, look, wish: OnMismatch| {
            let ids = ids.clone();
            Action::new(id, i18n::text(key, cx), look, move |window, cx| {
                window.close_dialog(cx);
                go(ids.clone(), wish, true, cx);
            })
        };
        let buttons = vec![
            cancel("gate-cancel", cx),
            answer(
                "gate-as-is",
                "gate.place.as_is",
                ActionLook::Quiet,
                OnMismatch::AsIs,
            ),
            answer(
                "gate-fit",
                "gate.place.fit",
                ActionLook::Main,
                OnMismatch::Fit,
            ),
        ];
        dialog::titled(dialog, title, metrics::WINDOW, cx)
            .child(words(about, cx))
            .child(rows(differs))
            .child(answers(buttons))
    });
}

fn differences(question: &GeoQuestion, cx: &App) -> Vec<AnyElement> {
    let row = |key: &str, difference: &Option<Difference>| {
        let Difference { own, wanted } = difference.as_ref()?;
        let own = own.clone().unwrap_or_else(|| "?".to_owned());
        let values = [("own", &*own), ("wanted", &**wanted)];
        let text = i18n::locale(cx).fill("gate.place.change", &values);
        Some(FormRow::told(i18n::text(key, cx), text).into_any_element())
    };
    let rows = [
        row("profiles.fingerprint.time_zone", &question.time_zone),
        row("profiles.fingerprint.languages", &question.language),
    ];
    rows.into_iter().flatten().collect()
}

/// A profile without its browser is about to open.
#[cfg(feature = "test-support")]
pub fn open_for_pictures(cx: &mut App) {
    let ids = entries::lists(cx).profiles.iter().map(|card| card.id);
    launch(ids.take(1).collect(), cx);
}

/// Asks about the first profile there is something to ask about.
#[cfg(feature = "test-support")]
pub fn ask_for_pictures(about_place: bool, window: &mut Window, cx: &mut App) {
    let lists = entries::lists(cx);
    let ids = lists.profiles.iter().map(|card| card.id);
    if about_place {
        let asked = ids.filter(|id| is_asked(lists.session(*id))).collect();
        ask(asked, window, cx);
    } else {
        let bare: Vec<ProfileId> = ids.take(1).collect();
        ask_about_direct(bare.clone(), bare, window, cx);
    }
}
