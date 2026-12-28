//! What the window says when nothing goes out of the profiles of a proxy any more.

use gpui_kit::{App, SharedString};
use hp_domain::session::{Cut, CutReason};
use hp_domain::settings::DirectPolicy;
use hp_domain::{ProfileId, RouteId};
use hp_ui::components::action::ActionLook;
use hp_ui::{Icon, Tone};

use super::window::{Answer, Offer, Press, Says, in_names_order, naming};
use super::{Alarm, Said, Taken};
use crate::ui::i18n;
use crate::ui::profiles::entries;
use crate::ui::proxies::words;
use crate::ui::settings_store::SettingsStore;

/// A profile and the moment its network was cut.
pub type CutId = (ProfileId, i64);

/// One way that has broken off.
pub struct Stopped {
    pub route_id: RouteId,
    /// The person wants to hear nothing more until its profiles close.
    pub is_quiet: bool,
}

/// The way that broke off first, of those that are meant.
pub fn first(cx: &App, is_meant: impl Fn(&ProfileId, &Cut) -> bool) -> Option<RouteId> {
    let cuts = entries::lists(cx).cuts.iter();
    let cuts = cuts.filter(|(id, cut)| is_meant(id, cut));
    let first = cuts.min_by_key(|(_, cut)| cut.since);
    first.map(|(_, cut)| cut.route_id)
}

/// The first broken way the person has not heard of.
pub fn waiting(cx: &App) -> Option<RouteId> {
    let Alarm { put_off, quiet, .. } = cx.global::<Alarm>();
    first(cx, |id, cut| {
        !quiet.contains(id) && !put_off.contains(&(*id, cut.since))
    })
}

/// What has happened, as its texts are called.
fn name(cut: &Cut) -> &'static str {
    match cut.why {
        CutReason::Moved { .. } if cut.route_id == RouteId::DIRECT => "own_moved",
        CutReason::Moved {
            may_be_bare: true, ..
        } => "unsure",
        _ => cut.why.name(),
    }
}

/// That nothing goes out, and why, in one line.
pub fn line(cut: &Cut, cx: &App) -> SharedString {
    i18n::text(&format!("broken.line.{}", name(cut)), cx)
}

/// The same in full.
fn reason(cut: &Cut, cx: &App) -> SharedString {
    let key = format!("broken.why.{}", name(cut));
    match &cut.why {
        CutReason::Proxy { problem, .. } => {
            i18n::text_with(&key, "problem", &words::net_problem(*problem, cx), cx)
        }
        CutReason::Moved { place, .. } => {
            i18n::text_with(&key, "place", &words::place(place, cx), cx)
        }
        CutReason::Bare | CutReason::Unclear => i18n::text(&key, cx),
    }
}

impl Stopped {
    pub fn new(route_id: RouteId, cx: &App) -> Self {
        let mut stopped = Self {
            route_id,
            is_quiet: false,
        };
        let quiet = &cx.global::<Alarm>().quiet;
        stopped.is_quiet = stopped.ids(cx).iter().all(|id| quiet.contains(id));
        stopped
    }

    /// The profiles nothing goes out of, in the order of their names.
    fn profiles(&self, cx: &App) -> Vec<(ProfileId, Cut)> {
        let cuts = entries::lists(cx).cuts.iter();
        let cuts = cuts.filter(|(_, cut)| cut.route_id == self.route_id);
        let cuts = cuts.map(|(id, cut)| (*id, cut.clone())).collect();
        in_names_order(cuts, cx)
    }

    pub fn ids(&self, cx: &App) -> Vec<ProfileId> {
        self.profiles(cx).into_iter().map(|(id, _)| id).collect()
    }

    /// Whatever the answer is, nothing more is said about the present cuts.
    pub fn take_answer(&self, cx: &mut App) -> Taken {
        let cuts = self.profiles(cx);
        let ids: Vec<ProfileId> = cuts.iter().map(|(id, _)| *id).collect();
        let cuts = cuts.into_iter().map(|(id, cut)| (id, cut.since));
        let Alarm { put_off, quiet, .. } = cx.global_mut();
        let new = cuts.filter(|cut| put_off.insert(*cut)).collect();
        if self.is_quiet {
            quiet.extend(&ids);
        } else {
            quiet.retain(|id| !ids.contains(id));
        }
        Taken {
            by_way: vec![(self.route_id, ids)],
            wishes: Vec::new(),
            said: Said::Cuts(new),
        }
    }

    pub fn says(&self, cx: &App) -> Says {
        let cuts = self.profiles(cx);
        let ids: Vec<ProfileId> = cuts.iter().map(|(id, _)| *id).collect();
        let why = cuts.first().map(|(_, cut)| reason(cut, cx));
        let shut = naming("broken.shut", &ids, cx);
        // Without a proxy there is nothing to hide it.
        let is_hidden = self.route_id != RouteId::DIRECT
            && cuts
                .iter()
                .all(|(_, cut)| matches!(name(cut), "proxy" | "moved"));
        let whom = if is_hidden {
            format!("{} {shut}", i18n::text("broken.safe", cx)).into()
        } else {
            shut
        };
        let is_one = ids.len() == 1;
        let quiet = if is_one {
            "broken.quiet"
        } else {
            "broken.quiet_all"
        };
        Says {
            tile: (Icon::Alert, Tone::Peach),
            title: i18n::text("broken.title", cx),
            route_ids: vec![self.route_id],
            profiles: ids.len(),
            facts: why.into_iter().collect(),
            whom,
            offers: Self::offers(&cuts, cx),
            tick: i18n::text(quiet, cx),
            is_ticked: self.is_quiet,
        }
    }

    fn offers(cuts: &[(ProfileId, Cut)], cx: &App) -> Vec<Vec<Offer>> {
        // What the person waits for, and what goes on although the way is not what it was.
        let (wait, label, does) = match cuts.first().map_or("", |(_, cut)| name(cut)) {
            "moved" => ("broken.wait_country", "broken.as_it_is", Answer::Restart),
            "unsure" => ("broken.wait_same", "broken.as_it_is", Answer::Anyway),
            "own_moved" => ("broken.wait_same", "broken.as_it_is", Answer::Bare),
            _ => ("broken.wait", "broken.direct", Answer::Bare),
        };
        let button = |id, label, look, press| Offer {
            id,
            label,
            look,
            press,
        };
        let answer = Press::Answer;
        let is_forbidden = SettingsStore::db(cx).launch_direct_policy == DirectPolicy::Deny;
        let look = if does.shows_computer() {
            ActionLook::Warning
        } else {
            ActionLook::Quiet
        };
        let may = !is_forbidden || !does.shows_computer();
        let anyway = may.then(|| vec![button("broken-anyway", label, look, answer(does))]);
        let leave = button("broken-wait", wait, ActionLook::Main, answer(Answer::Leave));
        let rows = [vec![leave], Offer::elsewhere(cuts.len(), 1)];
        rows.into_iter().chain(anyway).collect()
    }
}
