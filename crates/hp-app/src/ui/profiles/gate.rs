//! Questions before a profile goes online (07 §12): without its browser, without a proxy, behind
//! one that does not work or hides nothing, or with a fingerprint that tells of another place than
//! the proxy does.

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, AppContext as _, AsyncApp, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Window,
};
use hp_domain::command::profiles::{ProfileBulkUpdate, ProfilePart};
use hp_domain::command::routes::RouteDistribute;
use hp_domain::command::sessions::{ProfileLaunch, ProfileReroute};
use hp_domain::engine::EngineVersion;
use hp_domain::error::CommandError;
use hp_domain::identity::{ComputerChange, ScreenSize};
use hp_domain::profile::ProfileCard;
use hp_domain::route::Place;
use hp_domain::session::{Difference, GeoQuestion, LaunchProblem, OnMismatch, SessionState};
use hp_domain::settings::DirectPolicy;
use hp_domain::{ProfileId, RouteId};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::form::{FormGroup, FormRow};
use hp_ui::metrics;

use super::broken::{self, Answer};
use super::{entries, fingerprint, opening, password, send, undo};
use crate::ui::awaited::{self, Awaited, Awaits};
use crate::ui::card::{cancel, trouble};
use crate::ui::confirm::{self, Question};
use crate::ui::core_link::CoreLink;
use crate::ui::proxies::{self, pick};
use crate::ui::settings_store::SettingsStore;
use crate::ui::{Ui, engines, i18n, in_memory, window};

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
        ask_about_disk(profile_ids, cx);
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

/// Whoever opens a disposable profile may want it to stay off the disk.
fn ask_about_disk(profile_ids: Vec<ProfileId>, cx: &mut App) {
    let lists = entries::lists(cx);
    let mut cards = profile_ids.iter().filter_map(|id| lists.profile(*id));
    if !cards.any(in_memory::is_disposable) {
        ask_about_way(profile_ids, cx);
        return;
    }
    in_memory::look_again(cx, |cx| {
        let lists = entries::lists(cx);
        let cards = profile_ids.iter().filter_map(|id| lists.profile(*id));
        if !in_memory::is_to_offer(cards, cx) {
            ask_about_way(profile_ids, cx);
            return;
        }
        window::with_window(cx, |window, cx| {
            let then = move |_: &mut Window, cx: &mut App| ask_about_way(profile_ids.clone(), cx);
            in_memory::offer(then, window, cx);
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
    begin(request, cx);
}

/// The rows tell how the profiles are as soon as the core has answered.
fn begin(request: ProfileLaunch, cx: &mut App) {
    send(request, cx, |sessions, _, cx| {
        let profiles = Ui::global(cx).profiles.clone();
        profiles.update(cx, |profiles, cx| profiles.learn_sessions(sessions, cx));
    });
}

pub(super) fn ask_about_direct(
    all: Vec<ProfileId>,
    bare: Vec<ProfileId>,
    window: &mut Window,
    cx: &mut App,
) {
    let never_again: Entity<bool> = cx.new(|_| false);
    window.open_dialog(cx, move |dialog, _, cx| {
        let title = i18n::text_counted("gate.direct.title", bare.len(), cx);
        let choose = choose_proxy(RouteId::DIRECT, all.clone(), bare.clone(), cx);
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
                        let quiet = ProfileBulkUpdate {
                            profile_ids: bare.clone(),
                            set_skip_direct_prompt: Some(true),
                            ..ProfileBulkUpdate::default()
                        };
                        send(quiet, cx, |_, _, _| {});
                    }
                    go(all.clone(), OnMismatch::Ask, true, cx);
                },
            )
        };
        let toggled = never_again.clone();
        let change = move |is_on: bool, window: &mut Window, cx: &mut App| {
            toggled.update(cx, |on, _| *on = is_on);
            window.refresh();
        };
        let remember = CheckRow::new(
            "gate-never-again",
            i18n::text_counted("gate.direct.never_again", bare.len(), cx),
            *never_again.read(cx),
            change,
        );
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(
            Contents::new()
                .about(i18n::text("gate.direct.text", cx))
                .child(remember)
                .buttons([cancel("gate-cancel", cx), yes, choose]),
        )
    });
}

/// Gives other proxies to those that have this one, and opens `all` with them at last.
fn choose_proxy(present: RouteId, all: Vec<ProfileId>, theirs: Vec<ProfileId>, cx: &App) -> Action {
    let label = i18n::text("gate.direct.choose", cx);
    Action::new("gate-choose", label, ActionLook::Main, move |window, cx| {
        window.close_dialog(cx);
        let (all, theirs) = (all.clone(), theirs.clone());
        // The next dialog cannot open while this one is still there.
        window.defer(cx, move |window, cx| {
            let open = move |_: &mut Window, cx: &mut App| {
                go(all.clone(), OnMismatch::Ask, false, cx);
            };
            pick::open_instead_of(present, give(theirs, open), window, cx);
        });
    })
}

/// Gives the picked proxies to the profiles.
pub fn give(
    profile_ids: Vec<ProfileId>,
    then: impl Fn(&mut Window, &mut App) + 'static,
) -> impl Fn(Vec<RouteId>, &mut Window, &mut App) {
    let then = Rc::new(then);
    move |route_ids, _, cx| {
        let given = RouteDistribute {
            profile_ids: profile_ids.clone(),
            route_ids,
        };
        let then = Rc::clone(&then);
        send(given.clone(), cx, move |before, window, cx| {
            undo::changed(before.profiles, [ProfilePart::Route], window, cx);
            offer_now(&given, window, cx);
            then(window, cx);
        });
    }
}

/// A browser that is open goes on through the proxy it has opened with. The person may want the
/// one it has been given at once.
pub fn offer_now(given: &RouteDistribute, window: &mut Window, cx: &mut App) {
    let lists = entries::lists(cx);
    let is_open = |id: ProfileId| matches!(lists.session(id), Some(SessionState::Running { .. }));
    let in_turn = given.route_ids.iter().copied().cycle();
    let mut by_way: BTreeMap<RouteId, Vec<ProfileId>> = BTreeMap::new();
    for (id, route_id) in given.profile_ids.iter().copied().zip(in_turn) {
        if is_open(id) && lists.way_of(id) != Some(route_id) {
            by_way.entry(route_id).or_default().push(id);
        }
    }
    if by_way.is_empty() {
        return;
    }
    let is_bare = |id: &ProfileId| lists.way_of(*id) == Some(RouteId::DIRECT);
    let are_bare = by_way.values().flatten().any(is_bare);
    // One window cannot open while the other is still there.
    window.defer(cx, move |window, cx| {
        let offer = cx.new(|_| Reroute {
            awaited: Awaited::default(),
            are_bare,
            by_way: by_way.into_iter().collect(),
        });
        let title = |_: &Reroute, cx: &App| i18n::text("broken.now_title", cx);
        awaited::open(&offer, title, window, cx);
    });
}

/// A way, and the profiles that are to go it.
pub type Way = (RouteId, Vec<ProfileId>);

/// Asks for all of these ways at once: one that is refused stops nothing for the others. Answers
/// with those that were. `allow_bare`: the person knows that a proxy may hide nothing.
pub async fn reroute(
    by_way: Vec<Way>,
    only_now: bool,
    allow_bare: bool,
    core: &CoreLink,
) -> Vec<(Way, CommandError)> {
    let ask = |way: Way| {
        let request = ProfileReroute {
            route_id: way.0,
            profile_ids: way.1.clone(),
            only_now,
            allow_bare,
        };
        (way, core.call(request))
    };
    let asked: Vec<_> = by_way.into_iter().map(ask).collect();
    let mut refused = Vec::new();
    for (way, answer) in asked {
        if let Err(error) = answer.await {
            refused.push((way, error));
        }
    }
    refused
}

/// Whether open profiles are to go on by their new ways at once.
struct Reroute {
    awaited: Awaited,
    /// Some of them go without a proxy now.
    are_bare: bool,
    by_way: Vec<Way>,
}

impl Awaits for Reroute {
    fn awaited(&mut self) -> &mut Awaited {
        &mut self.awaited
    }
}

impl Reroute {
    /// Every new way is tried first, and that takes some seconds. The question stays for those that
    /// do not work.
    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.awaited.begin() {
            return;
        }
        cx.notify();
        let (core, by_way) = (Ui::global(cx).core.clone(), self.by_way.clone());
        cx.spawn_in(window, async move |this, cx| {
            let refused = reroute(by_way, false, false, &core).await;
            let Some(((route_id, _), error)) = refused.first() else {
                let _ = this.update_in(cx, |this, window, cx| this.awaited.close(window, cx));
                return;
            };
            AsyncApp::update(cx, |cx| {
                let problem = broken::refusal(Answer::Through(*route_id), error, cx);
                awaited::refuse(&this, problem, cx);
            });
            let left = refused.into_iter().map(|(way, _)| way).collect();
            let _ = this.update(cx, |this, _| this.by_way = left);
        })
        .detach();
    }
}

impl Render for Reroute {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let later = Action::new(
            "proxy-later",
            i18n::text("broken.next_time", cx),
            ActionLook::Quiet,
            gpui_kit::component::WindowExt::close_dialog,
        );
        let now = Action::new(
            "proxy-now",
            i18n::text("broken.now", cx),
            ActionLook::Main,
            move |window, cx| this.update(cx, |this, cx| this.go(window, cx)),
        );
        let text = i18n::text("broken.now_text", cx);
        let text = if self.are_bare {
            format!("{} {text}", i18n::text("broken.now_bare", cx)).into()
        } else {
            text
        };
        Contents::new()
            .about(text)
            .children(self.awaited.problem().map(|text| trouble(text, cx)))
            .buttons([later, now.busy(self.awaited.is_busy())])
    }
}

/// The question a profile did not open with.
pub fn question_of(state: Option<&SessionState>) -> Option<&GeoQuestion> {
    match state {
        Some(SessionState::Failed(LaunchProblem::Geo(question))) => Some(question),
        _ => None,
    }
}

/// What has kept a profile from opening and waits for a word of the person, in the order it is
/// asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Foreign,
    Computer,
    Proxy,
    Bare { is_sure: bool },
    Place,
}

fn kind_of(card: Option<&ProfileCard>, state: Option<&SessionState>) -> Option<Kind> {
    let Some(SessionState::Failed(problem)) = state else {
        return None;
    };
    match problem {
        LaunchProblem::ForeignExtensions { .. } => Some(Kind::Foreign),
        LaunchProblem::Computer { .. } => Some(Kind::Computer),
        // Another proxy would help.
        LaunchProblem::Proxy { .. }
        | LaunchProblem::NoProgram { .. }
        | LaunchProblem::PasswordLost
        | LaunchProblem::KeyRefused
        | LaunchProblem::ExitUnknown
        | LaunchProblem::ExitChanging
        | LaunchProblem::PlaceUnknown { .. }
        | LaunchProblem::NoRoute => card
            .is_some_and(|card| card.route_id != RouteId::DIRECT)
            .then_some(Kind::Proxy),
        LaunchProblem::Bare { is_sure, .. } => Some(Kind::Bare { is_sure: *is_sure }),
        LaunchProblem::Geo(_) => Some(Kind::Place),
        _ => None,
    }
}

/// Whether a profile in this state waits for a word of the person.
pub fn is_asked(card: Option<&ProfileCard>, state: Option<&SessionState>) -> bool {
    kind_of(card, state).is_some()
}

/// Asks about what has kept these profiles from opening, about one kind of it at a time. Answers
/// with those it has asked about; the others are still to be asked.
pub fn ask(ids: &[ProfileId], window: &mut Window, cx: &mut App) -> Vec<ProfileId> {
    let lists = entries::lists(cx);
    let kind_of = |id: &ProfileId| kind_of(lists.profile(*id), lists.session(*id));
    let Some(kind) = ids.iter().filter_map(kind_of).min() else {
        return Vec::new();
    };
    let same = ids.iter().filter(|id| kind_of(id) == Some(kind));
    let same: Vec<ProfileId> = same.copied().collect();
    match kind {
        Kind::Foreign => ask_about_foreign(same.clone(), window, cx),
        Kind::Computer => ask_about_computer(same.clone(), window, cx),
        Kind::Proxy => ask_about_proxy(same.clone(), window, cx),
        Kind::Bare { is_sure } => ask_about_bare(same.clone(), is_sure, window, cx),
        Kind::Place => ask_about_place(same.clone(), window, cx),
    }
    same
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
        begin(request, cx);
    };
    confirm::ask(question, remove, window, cx);
}

/// What the fingerprint promises and this computer does not have: sites would find out.
fn ask_about_computer(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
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
                begin(request, cx);
            },
        );
        let title = i18n::text("gate.computer.title", cx);
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(
            Contents::new()
                .about(i18n::text("gate.computer.text", cx))
                .children(FormGroup::some(changed))
                .buttons([cancel("gate-cancel", cx), fit]),
        )
    });
}

fn change_row(change: &ComputerChange, cx: &App) -> FormRow {
    let (key, own, wanted) = match change {
        ComputerChange::Cores { own, real } => ("cpu", own.to_string(), real.to_string()),
        ComputerChange::Memory { own, real } => ("memory", own.to_string(), real.to_string()),
        ComputerChange::Screen { own, real } => {
            let size = |screen: &ScreenSize| format!("{} × {}", screen.width, screen.height);
            ("screen", size(own), size(real))
        }
        ComputerChange::System { own, real } => {
            let name = |os| fingerprint::words::system(os).to_string();
            ("system", name(own), name(real))
        }
    };
    let values = [("own", &*own), ("wanted", &*wanted)];
    let text = i18n::locale(cx).fill("gate.place.change", &values);
    let name = i18n::text(&format!("profiles.fingerprint.{key}"), cx);
    FormRow::told(name, text)
}

/// Nothing gets through the proxy, so the browser has not even started.
fn ask_about_proxy(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let lists = entries::lists(cx);
        let mut ways = ids.iter().filter_map(|id| lists.profile(*id));
        let first = ways.next().map_or(RouteId::DIRECT, |card| card.route_id);
        let has_one_way = ways.all(|card| card.route_id == first);
        let proxy = has_one_way.then(|| {
            let label = i18n::text("proxies.what.proxy", cx);
            FormRow::told(label, proxies::words::name(first, cx))
        });
        let mut problems = ids.iter().filter_map(|id| match lists.session(*id) {
            Some(SessionState::Failed(problem)) => Some(opening::explain(problem, cx)),
            _ => None,
        });
        let problem = problems.next().unwrap_or_default();
        let text = if problems.all(|other| other == problem) {
            problem
        } else {
            i18n::text("gate.proxy.text_many", cx)
        };
        let again = {
            let ids = ids.clone();
            let label = i18n::text("profiles.try_again", cx);
            Action::new("gate-again", label, ActionLook::Quiet, move |window, cx| {
                window.close_dialog(cx);
                go(ids.clone(), OnMismatch::Ask, false, cx);
            })
        };
        let choose = choose_proxy(first, ids.clone(), ids.clone(), cx);
        let title = i18n::text_counted("gate.proxy.title", ids.len(), cx);
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(
            Contents::new()
                .about(text)
                .children(FormGroup::some(proxy))
                .buttons([cancel("gate-cancel", cx), again, choose]),
        )
    });
}

/// Where a proxy comes out of which nobody can tell whether it is switched off.
fn place_of(state: Option<&SessionState>) -> Option<&Place> {
    match state {
        Some(SessionState::Failed(LaunchProblem::Bare {
            is_sure: false,
            place,
        })) => place.as_ref(),
        _ => None,
    }
}

/// The proxy hides nothing, or nobody can tell whether it is switched off.
fn ask_about_bare(ids: Vec<ProfileId>, is_sure: bool, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let lists = entries::lists(cx);
        let place = match ids[..] {
            [id] => place_of(lists.session(id)),
            _ => None,
        };
        let known = [
            (
                "proxies.place",
                place.map(|it| proxies::words::place(it, cx)),
            ),
            (
                "proxies.network",
                place.and_then(|it| it.network.clone()).map(Into::into),
            ),
        ];
        let known = known.into_iter().filter_map(|(key, value)| {
            let value: SharedString = value?;
            Some(FormRow::told(i18n::text(key, cx), value))
        });
        let [title, text] = if is_sure {
            ["gate.bare.title", "gate.bare.text"]
        } else {
            ["gate.bare.title_unsure", "gate.bare.text_unsure"]
        };
        let present = ids.first().and_then(|id| lists.profile(*id));
        let present = present.map_or(RouteId::DIRECT, |card| card.route_id);
        let is_forbidden = SettingsStore::db(cx).launch_direct_policy == DirectPolicy::Deny;
        let anyway = (!is_forbidden).then(|| {
            let ids = ids.clone();
            let label = i18n::text("gate.place.as_is", cx);
            Action::new(
                "gate-bare",
                label,
                ActionLook::Warning,
                move |window, cx| {
                    window.close_dialog(cx);
                    let request = ProfileLaunch {
                        profile_ids: ids.clone(),
                        allow_bare: true,
                        ..ProfileLaunch::default()
                    };
                    begin(request, cx);
                },
            )
        });
        let forbidden =
            is_forbidden.then(|| trouble(i18n::text("profiles.problem.direct_forbidden", cx), cx));
        let choose = choose_proxy(present, ids.clone(), ids.clone(), cx);
        let buttons = [Some(cancel("gate-cancel", cx)), anyway, Some(choose)];
        dialog::titled(dialog, i18n::text(title, cx), metrics::WINDOW, cx).child(
            Contents::new()
                .about(i18n::text(text, cx))
                .children(FormGroup::some(known))
                .children(forbidden)
                .buttons(buttons.into_iter().flatten()),
        )
    });
}

/// Asks what to do with profiles whose fingerprint tells of another place.
fn ask_about_place(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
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
        let buttons = [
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
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(
            Contents::new()
                .about(about)
                .children(FormGroup::some(differs))
                .buttons(buttons),
        )
    });
}

fn differences(question: &GeoQuestion, cx: &App) -> Vec<FormRow> {
    let row = |key: &str, difference: &Option<Difference>| {
        let Difference { own, wanted } = difference.as_ref()?;
        let own = own.clone().unwrap_or_else(|| "?".to_owned());
        let values = [("own", &*own), ("wanted", &**wanted)];
        let text = i18n::locale(cx).fill("gate.place.change", &values);
        Some(FormRow::told(i18n::text(key, cx), text))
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
        let all: Vec<ProfileId> = ids.collect();
        ask(&all, window, cx);
    } else {
        let bare: Vec<ProfileId> = ids.take(1).collect();
        ask_about_direct(bare.clone(), bare, window, cx);
    }
}
