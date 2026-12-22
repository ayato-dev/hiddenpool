//! Opening and closing profiles: what a profile is doing and the one thing to press about it
//! (07 §3.6, §14).

use gpui_kit::{App, SharedString};
use hp_domain::ProfileId;
use hp_domain::command::sessions::{ProfileLaunch, ProfileStop};
use hp_domain::session::{LaunchProblem, SessionState};
use hp_ui::Icon;

use super::send;
use crate::ui::section::Section;
use crate::ui::{Ui, i18n};

/// What a press does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Open,
    Close,
    /// The browser does not listen: end it.
    End,
    /// There is no browser yet.
    GetBrowser,
}

/// The button of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Button {
    pub press: Press,
    pub icon: Icon,
    /// The key of its words.
    pub label: &'static str,
}

/// `None`: the profile is closed and nothing is wrong with it.
pub fn button(state: Option<&SessionState>) -> Button {
    let (press, icon, label) = match state {
        Some(SessionState::Queued) => (Press::Close, Icon::Close, "profiles.queued"),
        Some(SessionState::Starting) => (Press::Close, Icon::Close, "profiles.starting"),
        Some(SessionState::Running { .. }) => (Press::Close, Icon::Stop, "profiles.close"),
        Some(SessionState::Closing { stuck: false }) => {
            (Press::Close, Icon::Stop, "profiles.closing")
        }
        Some(SessionState::Closing { stuck: true }) => (Press::End, Icon::Close, "profiles.end"),
        Some(SessionState::Failed(LaunchProblem::NotInstalled | LaunchProblem::Damaged)) => {
            (Press::GetBrowser, Icon::Globe, "profiles.get_browser")
        }
        None | Some(SessionState::Failed(_)) => (Press::Open, Icon::Play, "profiles.launch"),
    };
    Button { press, icon, label }
}

pub fn press(press: Press, profile_ids: Vec<ProfileId>, cx: &mut App) {
    match press {
        Press::Open => send(ProfileLaunch { profile_ids }, cx, |_, _, _| {}),
        Press::Close | Press::End => {
            let force = press == Press::End;
            send(ProfileStop { profile_ids, force }, cx, |_, _, _| {});
        }
        Press::GetBrowser => {
            Ui::global(cx).section.clone().update(cx, |section, cx| {
                *section = Section::Engines;
                cx.notify();
            });
        }
    }
}

/// Why the profile is not open, or what it waits for.
pub fn trouble(state: Option<&SessionState>, cx: &App) -> Option<SharedString> {
    let problem = match state? {
        SessionState::Failed(problem) => problem,
        SessionState::Closing { stuck: true } => {
            return Some(i18n::text("profiles.problem.stuck", cx));
        }
        _ => return None,
    };
    let key = match problem {
        LaunchProblem::NotInstalled => "not_installed",
        LaunchProblem::Damaged => "damaged",
        LaunchProblem::Blocked => "blocked",
        LaunchProblem::InUse => "in_use",
        LaunchProblem::Refused { reason } => {
            return Some(i18n::text_with(
                "profiles.problem.refused",
                "reason",
                reason,
                cx,
            ));
        }
        LaunchProblem::NoWindow => "no_window",
        LaunchProblem::Disk => "disk",
        LaunchProblem::NoNetwork => "no_network",
        LaunchProblem::PasswordLost => "password_lost",
        LaunchProblem::PortTaken => "port_taken",
        LaunchProblem::NetworkLost => "network_lost",
        LaunchProblem::Crashed { code } => {
            let code = format!("{code:#x}");
            return Some(i18n::text_with(
                "profiles.problem.crashed",
                "code",
                &code,
                cx,
            ));
        }
        LaunchProblem::Internal => "internal",
    };
    Some(i18n::text(&format!("profiles.problem.{key}"), cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_one_thing_to_press_in_every_state() {
        let failed = |problem| Some(SessionState::Failed(problem));
        for (state, expected) in [
            (None, Press::Open),
            (Some(SessionState::Queued), Press::Close),
            (Some(SessionState::Starting), Press::Close),
            (Some(SessionState::Running { since: 0 }), Press::Close),
            (Some(SessionState::Closing { stuck: false }), Press::Close),
            (Some(SessionState::Closing { stuck: true }), Press::End),
            (failed(LaunchProblem::NotInstalled), Press::GetBrowser),
            (failed(LaunchProblem::Damaged), Press::GetBrowser),
            (failed(LaunchProblem::NoWindow), Press::Open),
        ] {
            assert_eq!(button(state.as_ref()).press, expected, "{state:?}");
        }
    }
}
