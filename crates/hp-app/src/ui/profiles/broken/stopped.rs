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

/// That nothing goes out, and why, in one line.
pub fn line(cut: &Cut, cx: &App) -> SharedString {
    let key = match &cut.why {
        CutReason::Proxy { .. } => "proxy",
        CutReason::Moved { .. } if cut.route_id == RouteId::DIRECT => "own_moved",
        CutReason::Moved { .. } => "moved",
        CutReason::Bare => "bare",
        CutReason::Unclear => "unclear",
    };
    i18n::text(&format!("broken.line.{key}"), cx)
}

/// The same in full.
fn reason(cut: &Cut, cx: &App) -> SharedString {
    match &cut.why {
        CutReason::Proxy { problem, .. } => {
            let problem = words::net_problem(*problem, cx);
            i18n::text_with("broken.why.proxy", "problem", &problem, cx)
        }
        CutReason::Moved { place } => {
            let is_straight = cut.route_id == RouteId::DIRECT;
            let key = if is_straight { "own_moved" } else { "moved" };
            let place = words::place(place, cx);
            i18n::text_with(&format!("broken.why.{key}"), "place", &place, cx)
        }
        CutReason::Bare => i18n::text("broken.why.bare", cx),
        CutReason::Unclear => i18n::text("broken.why.unclear", cx),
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
            && cuts.iter().all(|(_, cut)| {
                matches!(cut.why, CutReason::Proxy { .. } | CutReason::Moved { .. })
            });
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
            offers: self.offers(&cuts, cx),
            tick: i18n::text(quiet, cx),
            is_ticked: self.is_quiet,
        }
    }

    fn offers(&self, cuts: &[(ProfileId, Cut)], cx: &App) -> Vec<Vec<Offer>> {
        let has_moved = matches!(
            cuts.first(),
            Some((_, cut)) if matches!(cut.why, CutReason::Moved { .. })
        );
        let wait = match has_moved {
            false => "broken.wait",
            true if self.route_id == RouteId::DIRECT => "broken.wait_same",
            true => "broken.wait_country",
        };
        let button = |id, label, look, press| Offer {
            id,
            label,
            look,
            press,
        };
        let (quiet, answer) = (ActionLook::Quiet, Press::Answer);
        let policy = SettingsStore::db(cx).launch_direct_policy;
        let is_straight = self.route_id == RouteId::DIRECT;
        // What goes on although the way is not what it was.
        let anyway = match has_moved {
            // The real address stays hidden behind the proxy.
            true if !is_straight => Some(("broken.as_it_is", quiet, Answer::Restart)),
            true => Some(("broken.as_it_is", ActionLook::Warning, Answer::Bare)),
            false => (policy != DirectPolicy::Deny).then_some((
                "broken.direct",
                ActionLook::Warning,
                Answer::Bare,
            )),
        };
        let anyway = anyway
            .map(|(label, look, does)| vec![button("broken-anyway", label, look, answer(does))]);
        let leave = button("broken-wait", wait, ActionLook::Main, answer(Answer::Leave));
        let rows = [vec![leave], Offer::elsewhere(cuts.len(), 1)];
        rows.into_iter().chain(anyway).collect()
    }
}
