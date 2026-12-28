//! Opening and closing profiles: what a profile is doing and the one thing to press about it
//! (07 §3.6, §14).

use gpui_kit::{App, SharedString};
use hp_domain::ProfileId;
use hp_domain::command::seals::ProfileLock;
use hp_domain::command::sessions::ProfileStop;
use hp_domain::engine::InstallProblem;
use hp_domain::geo::GeoBaseState;
use hp_domain::profile::ProfileCard;
use hp_domain::session::{Cut, Hold, LaunchProblem, NetworkState, SealProblem, SessionState};
use hp_ui::Icon;

use super::store::Asked;
use super::{broken, entries, gate, password, send};
use crate::ui::proxies::words;
use crate::ui::section::{self, Section};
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
            (Press::GetBrowser, Icon::Alert, "profiles.decide")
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

/// What goes on with a profile, in the words of its button. `None`: nothing, or its row tells it.
pub fn doing(state: Option<&SessionState>) -> Option<&'static str> {
    match state? {
        SessionState::Failed(_) => None,
        SessionState::Running { .. } => Some("profiles.is_open"),
        SessionState::Closing { .. } => Some("profiles.closing"),
        at_work => Some(button(Some(at_work), false).label),
    }
}

pub fn press(press: Press, profile_ids: Vec<ProfileId>, cx: &mut App) {
    match press {
        Press::Open => gate::launch(profile_ids, cx),
        Press::Decide => {
            let profiles = Ui::global(cx).profiles.clone();
            profiles.update(cx, |_, cx| cx.emit(Asked(profile_ids)));
        }
        Press::Close | Press::End => {
            let force = press == Press::End;
            send(ProfileStop { profile_ids, force }, cx, |_, _, _| {});
        }
        Press::Wait => {}
        // Whoever has pressed something holds the window until the press is over.
        Press::GoOn => cx.defer(broken::show),
        Press::Seal => seal_again(profile_ids, cx),
        Press::GetBrowser => section::open(Section::Engines, cx),
    }
}

/// What could not be encrypted is tried again. A profile that has not got its password yet has
/// to be given it once more: nobody remembers it. After a crash it may be needed for a locked one.
fn seal_again(profile_ids: Vec<ProfileId>, cx: &mut App) {
    let lists = entries::lists(cx);
    let card = |id: &ProfileId| lists.profile(*id);
    let (locked, others): (Vec<_>, Vec<_>) = profile_ids
        .into_iter()
        .partition(|id| card(id).is_some_and(ProfileCard::is_locked));
    let (sealed, plain): (Vec<_>, Vec<_>) = others
        .into_iter()
        .partition(|id| card(id).is_some_and(|card| card.seal.is_some()));
    if !sealed.is_empty() {
        let request = ProfileLock {
            profile_ids: sealed,
        };
        send(request, cx, |_, _, _| {});
    }
    // One window at a time.
    let (work, ids) = if locked.is_empty() {
        (password::Work::Give, plain)
    } else {
        (password::Work::Unlock, locked)
    };
    if !ids.is_empty() {
        cx.defer(move |cx| {
            window::with_window(cx, |window, cx| password::run(work, ids, window, cx));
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
    cut: Option<&Cut>,
    cx: &App,
) -> Option<SharedString> {
    let problem = match state? {
        SessionState::Running { .. } => {
            if let Some(cut) = cut {
                return Some(broken::line(cut, cx));
            }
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
    let of_seal = |part: &str, problem: SealProblem| {
        i18n::text(&format!("password.{part}.{}", key_of(problem)), cx)
    };
    match problem {
        LaunchProblem::Refused { reason } => {
            i18n::text_with("profiles.problem.refused", "reason", reason, cx)
        }
        LaunchProblem::NoProgram {
            reason: InstallProblem::Damaged,
        } => i18n::text("profiles.problem.program_damaged", cx),
        LaunchProblem::NoProgram { reason } => {
            let reason = engines::explain(*reason, cx);
            i18n::text_with("profiles.problem.no_program", "problem", &reason, cx)
        }
        LaunchProblem::Proxy { reason, .. } => words::net_problem(*reason, cx),
        LaunchProblem::PlaceUnknown { ip } => {
            i18n::text_with("profiles.problem.place_unknown", "ip", &ip.to_string(), cx)
        }
        LaunchProblem::Bare { is_sure: true, .. } => i18n::text("broken.why.bare", cx),
        LaunchProblem::Geo(question) => {
            let Some(place) = &question.place else {
                return i18n::text("profiles.problem.geo_direct", cx);
            };
            let country = words::country(&place.country, cx);
            i18n::text_with("profiles.problem.geo", "country", &country, cx)
        }
        LaunchProblem::ForeignExtensions { names } => {
            let names = names.join(", ");
            i18n::text_with("profiles.problem.foreign_extensions", "names", &names, cx)
        }
        LaunchProblem::NoExtension { name } => {
            i18n::text_with("profiles.problem.no_extension", "name", name, cx)
        }
        LaunchProblem::Crashed { code } => {
            let code = format!("{code:#x}");
            i18n::text_with("profiles.problem.crashed", "code", &code, cx)
        }
        LaunchProblem::NotOpened(problem) => of_seal("not_opened", *problem),
        LaunchProblem::NotSealed(problem) => of_seal("not_sealed", *problem),
        LaunchProblem::PasswordNotChanged(problem) => of_seal("not_changed", *problem),
        simple => i18n::text(&format!("profiles.problem.{}", simple.name()), cx),
    }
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
            LaunchProblem::NewerBrowser,
            LaunchProblem::Damaged,
            LaunchProblem::Blocked,
            LaunchProblem::InUse,
            LaunchProblem::NoProgram {
                reason: InstallProblem::Network,
            },
            LaunchProblem::NoProgram {
                reason: InstallProblem::Damaged,
            },
            LaunchProblem::Computer {
                changes: Vec::new(),
            },
            LaunchProblem::NoWindow,
            LaunchProblem::Silent,
            LaunchProblem::Disk,
            LaunchProblem::NoMemory,
            LaunchProblem::DriverFailed,
            LaunchProblem::MemoryLost,
            LaunchProblem::NotErased,
            LaunchProblem::NoNetwork,
            LaunchProblem::PasswordLost,
            LaunchProblem::KeyRefused,
            LaunchProblem::ExitUnknown,
            LaunchProblem::ExitChanging,
            LaunchProblem::NoGeoBase,
            LaunchProblem::PlaceUnknown {
                ip: [198, 51, 100, 1].into(),
            },
            LaunchProblem::DirectAsks,
            LaunchProblem::DirectForbidden,
            LaunchProblem::Bare {
                is_sure: true,
                place: None,
            },
            LaunchProblem::Bare {
                is_sure: false,
                place: None,
            },
            LaunchProblem::Geo(Box::new(nowhere)),
            LaunchProblem::ForeignExtensions {
                names: vec!["VPN".into()],
            },
            LaunchProblem::NoExtension {
                name: "Notes".into(),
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
            problems.push(LaunchProblem::PasswordNotChanged(problem));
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
                is_words(&trouble(Some(&SessionState::Failed(problem)), None, None, cx).unwrap());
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
                InstallProblem::InUse,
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
            // There is nothing to download.
            (failed(LaunchProblem::NewerBrowser), Press::Open),
            (failed(LaunchProblem::Damaged), Press::GetBrowser),
            (failed(LaunchProblem::NoWindow), Press::Open),
        ] {
            assert_eq!(button(state.as_ref(), false).press, expected, "{state:?}");
        }
    }
}
