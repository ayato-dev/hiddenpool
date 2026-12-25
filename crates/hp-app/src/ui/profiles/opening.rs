//! Opening and closing profiles: what a profile is doing and the one thing to press about it
//! (07 §3.6, §14).

use gpui_kit::{App, SharedString};
use hp_domain::ProfileId;
use hp_domain::command::seals::ProfileLock;
use hp_domain::command::sessions::ProfileStop;
use hp_domain::geo::GeoBaseState;
use hp_domain::profile::ProfileCard;
use hp_domain::session::{Hold, LaunchProblem, NetworkState, SealProblem, SessionState};
use hp_ui::Icon;

use super::{broken, entries, gate, password, send};
use crate::ui::proxies::words;
use crate::ui::section::Section;
use crate::ui::{Ui, engines, i18n, window};

/// What a press does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Open,
    Close,
    /// The browser does not listen: end it.
    End,
    /// The files of its browser are damaged: they are put right among the browsers.
    GetBrowser,
    /// The fingerprint and the proxy tell of different places.
    Decide,
    /// The work with its data has to come to an end.
    Wait,
    /// Its data lie in the open: try to encrypt them again.
    Seal,
    /// Its proxy has broken off: say how to go on.
    GoOn,
}

/// The button of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Button {
    pub press: Press,
    pub icon: Icon,
    /// The key of its words.
    pub label: &'static str,
}

/// `None`: the profile is closed and nothing is wrong with it. `is_cut`: nothing goes out of it.
pub fn button(state: Option<&SessionState>, is_cut: bool) -> Button {
    let (press, icon, label) = match state {
        Some(SessionState::Running { .. }) if is_cut => {
            (Press::GoOn, Icon::Alert, "profiles.decide")
        }
        Some(SessionState::AwaitsBrowser) => {
            (Press::Close, Icon::Close, "missing_browser.on_its_way")
        }
        Some(SessionState::Queued) => (Press::Close, Icon::Close, "profiles.queued"),
        Some(SessionState::Starting) => (Press::Close, Icon::Close, "profiles.starting"),
        Some(SessionState::Running { .. }) => (Press::Close, Icon::Stop, "profiles.close"),
        Some(SessionState::Closing { stuck: false }) => {
            (Press::Close, Icon::Stop, "profiles.closing")
        }
        Some(SessionState::Closing { stuck: true }) => (Press::End, Icon::Close, "profiles.end"),
        // Whoever opens it is asked whether to download the browser.
        Some(SessionState::Failed(LaunchProblem::NotInstalled)) => {
            (Press::Open, Icon::Download, "profiles.get_browser")
        }
        Some(SessionState::Failed(LaunchProblem::Damaged)) => {
            (Press::GetBrowser, Icon::Download, "profiles.get_browser")
        }
        Some(SessionState::Failed(
            LaunchProblem::Geo(_)
            | LaunchProblem::Computer { .. }
            | LaunchProblem::ForeignExtensions { .. },
        )) => (Press::Decide, Icon::Alert, "profiles.decide"),
        Some(SessionState::Unsealing { .. }) => (Press::Close, Icon::Close, "profiles.unsealing"),
        Some(SessionState::Sealing { .. }) => (Press::Wait, Icon::Hourglass, "profiles.sealing"),
        Some(SessionState::Moving { .. }) => (Press::Wait, Icon::Hourglass, "profiles.moving"),
        Some(SessionState::Failed(LaunchProblem::NotSealed(_))) => {
            (Press::Seal, Icon::Lock, "profiles.seal_again")
        }
        None | Some(SessionState::Failed(_)) => (Press::Open, Icon::Play, "profiles.launch"),
    };
    Button { press, icon, label }
}

pub fn press(press: Press, profile_ids: Vec<ProfileId>, cx: &mut App) {
    match press {
        Press::Open => gate::launch(profile_ids, cx),
        Press::Decide => {
            // Whoever has pressed something holds the window until the press is over.
            cx.defer(|cx| {
                window::with_window(cx, |window, cx| {
                    gate::ask(profile_ids, window, cx);
                });
            });
        }
        Press::Close | Press::End => {
            let force = press == Press::End;
            send(ProfileStop { profile_ids, force }, cx, |_, _, _| {});
        }
        Press::Wait => {}
        // Whoever has pressed something holds the window until the press is over.
        Press::GoOn => cx.defer(broken::show),
        Press::Seal => seal_again(profile_ids, cx),
        Press::GetBrowser => {
            Ui::global(cx).section.clone().update(cx, |section, cx| {
                *section = Section::Engines;
                cx.notify();
            });
        }
    }
}

/// What could not be encrypted is tried again. A profile that has not got its password yet has
/// to be given it once more: nobody remembers it.
fn seal_again(profile_ids: Vec<ProfileId>, cx: &mut App) {
    let lists = entries::lists(cx);
    let has_password = |id: &ProfileId| lists.profile(*id).is_some_and(|card| card.seal.is_some());
    let (sealed, plain): (Vec<_>, Vec<_>) = profile_ids.into_iter().partition(has_password);
    if !sealed.is_empty() {
        let request = ProfileLock {
            profile_ids: sealed,
        };
        send(request, cx, |_, _, _| {});
    }
    if !plain.is_empty() {
        cx.defer(|cx| {
            window::with_window(cx, |window, cx| {
                password::run(password::Work::Give, plain, window, cx);
            });
        });
    }
}

/// What keeps a profile that is being opened: its browser, or the map of addresses the first
/// one needs.
pub fn waits_for(
    card: &ProfileCard,
    state: Option<&SessionState>,
    cx: &App,
) -> Option<SharedString> {
    let places = Ui::global(cx).proxies.read(cx).places();
    match (state, places) {
        (Some(SessionState::AwaitsBrowser), _) => engines::progress_for(card, cx),
        (Some(SessionState::Starting), GeoBaseState::Downloading { done, total }) if *total > 0 => {
            let (done, total) = (i18n::file_size(*done, cx), i18n::file_size(*total, cx));
            let values = [("done", &*done), ("total", &*total)];
            let text = i18n::locale(cx).fill("profiles.waits_for_places", &values);
            Some(text.into())
        }
        (
            Some(
                SessionState::Unsealing { done, whole }
                | SessionState::Sealing { done, whole }
                | SessionState::Moving { done, whole },
            ),
            _,
        ) if *whole > 0 => {
            let share = i18n::number(usize::try_from(done * 100 / whole).unwrap_or(100), cx);
            Some(i18n::text_with("profiles.done_share", "share", &share, cx))
        }
        _ => None,
    }
}

/// Who works with an open profile, when that is not simply the person.
pub fn held_by(hold: Option<&Hold>, cx: &App) -> Option<SharedString> {
    match hold? {
        Hold::Nobody => None,
        Hold::Agent { name } => Some(i18n::text_with("agents.at_work", "name", name, cx)),
        Hold::Person { .. } => Some(i18n::text("agents.with_you", cx)),
    }
}

/// Why the profile is not open, what it waits for, or what is wrong with its network.
pub fn trouble(
    state: Option<&SessionState>,
    network: Option<&NetworkState>,
    is_cut: bool,
    cx: &App,
) -> Option<SharedString> {
    let problem = match state? {
        SessionState::Running { .. } if is_cut => return Some(i18n::text("broken.row", cx)),
        SessionState::Running { .. } => {
            let network = network?;
            if network.is_down {
                return Some(i18n::text("profiles.problem.network_down", cx));
            }
            return network
                .trouble
                .map(|trouble| words::net_problem(trouble.problem, cx));
        }
        SessionState::Failed(problem) => problem,
        SessionState::Closing { stuck: true } => {
            return Some(i18n::text("profiles.problem.stuck", cx));
        }
        _ => return None,
    };
    Some(explain(problem, cx))
}

pub fn explain(problem: &LaunchProblem, cx: &App) -> SharedString {
    let key = match problem {
        LaunchProblem::NotInstalled => "not_installed",
        LaunchProblem::Damaged => "damaged",
        LaunchProblem::Blocked => "blocked",
        LaunchProblem::InUse => "in_use",
        LaunchProblem::Refused { reason } => {
            return i18n::text_with("profiles.problem.refused", "reason", reason, cx);
        }
        LaunchProblem::NoProgram { reason } => {
            let reason = engines::explain(*reason, cx);
            let key = "profiles.problem.no_program";
            return i18n::text_with(key, "problem", &reason, cx);
        }
        LaunchProblem::NoWindow => "no_window",
        LaunchProblem::Silent => "silent",
        LaunchProblem::Disk => "disk",
        LaunchProblem::NoNetwork => "no_network",
        LaunchProblem::PasswordLost => "password_lost",
        LaunchProblem::Proxy { reason, .. } => return words::net_problem(*reason, cx),
        LaunchProblem::ExitUnknown => "exit_unknown",
        LaunchProblem::ExitChanging => "exit_changing",
        LaunchProblem::NoGeoBase => "no_geo_base",
        LaunchProblem::PlaceUnknown { ip } => {
            let ip = ip.to_string();
            return i18n::text_with("profiles.problem.place_unknown", "ip", &ip, cx);
        }
        LaunchProblem::DirectAsks => "direct_asks",
        LaunchProblem::DirectForbidden => "direct_forbidden",
        LaunchProblem::Geo(question) => {
            let place = question.place.as_ref();
            let Some(place) = place else {
                return i18n::text("profiles.problem.geo_direct", cx);
            };
            let country = words::country(&place.country, cx);
            return i18n::text_with("profiles.problem.geo", "country", &country, cx);
        }
        LaunchProblem::ForeignExtensions { names } => {
            let names = names.join(", ");
            return i18n::text_with("profiles.problem.foreign_extensions", "names", &names, cx);
        }
        LaunchProblem::Computer { .. } => "computer",
        LaunchProblem::PortTaken => "port_taken",
        LaunchProblem::NetworkLost => "network_lost",
        LaunchProblem::Crashed { code } => {
            let code = format!("{code:#x}");
            return i18n::text_with("profiles.problem.crashed", "code", &code, cx);
        }
        LaunchProblem::NoRoute => "no_route",
        LaunchProblem::Locked => "locked",
        LaunchProblem::NotOpened(problem) => {
            return i18n::text(&format!("password.not_opened.{}", key_of(*problem)), cx);
        }
        LaunchProblem::NotSealed(problem) => {
            return i18n::text(&format!("password.not_sealed.{}", key_of(*problem)), cx);
        }
        LaunchProblem::Internal => "internal",
    };
    i18n::text(&format!("profiles.problem.{key}"), cx)
}

fn key_of(problem: SealProblem) -> &'static str {
    match problem {
        SealProblem::Locked => "locked",
        SealProblem::NoRoom => "no_room",
        SealProblem::Damaged => "damaged",
        SealProblem::Missing => "missing",
        SealProblem::Newer => "newer",
        SealProblem::Busy => "busy",
        SealProblem::Name => "name",
        SealProblem::Disk => "disk",
        SealProblem::Stopped => "stopped",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A text that is not there would show its key.
    #[cfg(feature = "test-support")]
    #[gpui_kit::test]
    fn every_problem_is_told_in_words(cx: &mut gpui_kit::TestAppContext) {
        use hp_domain::engine::InstallProblem;
        use hp_domain::route::{HopProblem, NetProblem};
        use hp_domain::session::GeoQuestion;

        let mut page = crate::ui::testing::Page::new(cx);
        let nowhere = GeoQuestion {
            place: None,
            time_zone: None,
            language: None,
        };
        let proxy = |reason| LaunchProblem::Proxy { hop: 0, reason };
        let mut problems = vec![
            LaunchProblem::NotInstalled,
            LaunchProblem::Damaged,
            LaunchProblem::Blocked,
            LaunchProblem::InUse,
            LaunchProblem::NoProgram {
                reason: InstallProblem::Network,
            },
            LaunchProblem::Computer {
                changes: Vec::new(),
            },
            LaunchProblem::NoWindow,
            LaunchProblem::Silent,
            LaunchProblem::Disk,
            LaunchProblem::NoNetwork,
            LaunchProblem::PasswordLost,
            LaunchProblem::ExitUnknown,
            LaunchProblem::ExitChanging,
            LaunchProblem::NoGeoBase,
            LaunchProblem::PlaceUnknown {
                ip: [198, 51, 100, 1].into(),
            },
            LaunchProblem::DirectAsks,
            LaunchProblem::DirectForbidden,
            LaunchProblem::Geo(Box::new(nowhere)),
            LaunchProblem::ForeignExtensions {
                names: vec!["VPN".into()],
            },
            LaunchProblem::PortTaken,
            LaunchProblem::NetworkLost,
            LaunchProblem::Crashed { code: 1 },
            LaunchProblem::NoRoute,
            LaunchProblem::Locked,
            LaunchProblem::Internal,
        ];
        for problem in [
            SealProblem::Locked,
            SealProblem::NoRoom,
            SealProblem::Damaged,
            SealProblem::Missing,
            SealProblem::Newer,
            SealProblem::Busy,
            SealProblem::Name,
            SealProblem::Disk,
            SealProblem::Stopped,
        ] {
            problems.push(LaunchProblem::NotOpened(problem));
            problems.push(LaunchProblem::NotSealed(problem));
        }
        let on_the_way = [
            NetProblem::ServerNotFound,
            NetProblem::ServerRefused,
            NetProblem::ServerSilent,
            NetProblem::Rejected,
            NetProblem::Certificate,
            NetProblem::Tls,
            NetProblem::SpeaksHttp,
            NetProblem::SpeaksSocks5,
            NetProblem::Nonsense,
            NetProblem::UnknownKind,
            NetProblem::HungUp,
            NetProblem::Unreachable,
        ];
        problems.extend(on_the_way.map(proxy));
        page.window.update(|_, cx| {
            let is_words = |text: &str| assert!(text.contains(' '), "{text}");
            for problem in problems {
                is_words(&trouble(Some(&SessionState::Failed(problem)), None, false, cx).unwrap());
            }
            for problem in on_the_way {
                let problem = HopProblem { hop: 1, problem };
                is_words(&words::problem_of(problem, true, cx));
            }
            for problem in [
                InstallProblem::Network,
                InstallProblem::Proxy,
                InstallProblem::Refused,
                InstallProblem::WrongFile,
                InstallProblem::NoSpace { needed: 1 },
                InstallProblem::Disk,
                InstallProblem::Damaged,
            ] {
                is_words(&crate::ui::engines::explain(problem, cx));
            }
        });
    }

    #[test]
    fn there_is_one_thing_to_press_in_every_state() {
        let failed = |problem| Some(SessionState::Failed(problem));
        for (state, expected) in [
            (None, Press::Open),
            (Some(SessionState::AwaitsBrowser), Press::Close),
            (Some(SessionState::Queued), Press::Close),
            (Some(SessionState::Starting), Press::Close),
            (Some(SessionState::Running { since: 0 }), Press::Close),
            (Some(SessionState::Closing { stuck: false }), Press::Close),
            (Some(SessionState::Closing { stuck: true }), Press::End),
            (failed(LaunchProblem::NotInstalled), Press::Open),
            (failed(LaunchProblem::Damaged), Press::GetBrowser),
            (failed(LaunchProblem::NoWindow), Press::Open),
        ] {
            assert_eq!(button(state.as_ref(), false).press, expected, "{state:?}");
        }
    }
}
