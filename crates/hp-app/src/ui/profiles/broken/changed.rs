//! What the window says when proxies show other addresses of the same country and pages go on, and
//! where that is ignored.

use gpui_kit::{App, Div, ParentElement as _, SharedString, Styled as _, Window, div};
use hp_domain::command::profiles::ProfileBulkUpdate;
use hp_domain::command::routes::RouteUpdate;
use hp_domain::error::CommandError;
use hp_domain::{ProfileId, RouteId};
use hp_ui::components::action::ActionLook;
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::FormRow;
use hp_ui::{Icon, Tone};

use super::Alarm;
use super::news::{Change, named};
use super::window::{Answer, Offer, Press, Says, in_names_order, naming, reopening};
use crate::ui::core_link::CoreLink;
use crate::ui::profiles::entries;
use crate::ui::proxies::words;
use crate::ui::{Ui, i18n};

/// Proxies that show another address now. Their number does not grow while the window is open.
pub struct Changed {
    pub route_ids: Vec<RouteId>,
    /// For what the person wants to hear nothing of it any more.
    pub ignored_for: Option<Scope>,
    /// Whom the last answer was for. If nothing has come of it, the window is about them alone.
    pub answered_for: Option<Vec<ProfileId>>,
    /// The sound that a restart is needed is heard once.
    pub has_asked: bool,
}

/// For what new addresses are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Until the profiles close.
    Session,
    /// Whichever proxy they get.
    Profiles,
    /// For all profiles, those too that come later.
    Proxies,
}

/// Whether the person has said to hear nothing of new addresses there. The core tells of them all
/// the same.
fn is_ignored(id: ProfileId, route_id: RouteId, cx: &App) -> bool {
    let profile = entries::lists(cx).profile(id);
    let proxy = Ui::global(cx).proxies.read(cx).card(route_id);
    profile.is_some_and(|card| card.ignores_new_address)
        || proxy.is_some_and(|card| card.ignores_new_address)
        || cx.global::<Alarm>().ignored.contains(&id)
}

fn changes(cx: &App) -> impl Iterator<Item = Change> + '_ {
    let all = entries::lists(cx).new_addresses.iter();
    all.map(|(id, new)| (*id, new.clone()))
}

/// What the person wants to hear of and has not yet. While the traffic of a profile is stopped,
/// that is all there is to say of it.
pub fn unheard(cx: &App) -> Vec<Change> {
    let cuts = &entries::lists(cx).cuts;
    let heard = &cx.global::<Alarm>().heard;
    let is_news = |change: &Change| {
        let (id, new) = change;
        !cuts.contains_key(id) && heard.is_new(change) && !is_ignored(*id, new.route_id, cx)
    };
    changes(cx).filter(is_news).collect()
}

/// For the row of a profile whose browser no longer fits its address.
pub fn restart_line(id: ProfileId, cx: &App) -> Option<SharedString> {
    let new = entries::lists(cx).new_addresses.get(&id)?;
    let is_told = !new.fits && !is_ignored(id, new.route_id, cx);
    is_told.then(|| i18n::text("new_address.line", cx))
}

/// The same for its window, where it stands whatever is ignored: it is so.
pub fn restart_alert(id: ProfileId, cx: &App) -> Option<SharedString> {
    let new = entries::lists(cx).new_addresses.get(&id)?;
    (!new.fits).then(|| i18n::text("new_address.alert", cx))
}

/// The row about it in the window of a profile and in that of a proxy.
pub fn setting(
    id: &'static str,
    is_ignored: bool,
    cx: &App,
    choose: impl Fn(bool, &mut Window, &mut App) + Clone + 'static,
) -> FormRow {
    let answers = [(false, "new_address.warn"), (true, "new_address.do_ignore")];
    let answers = answers.map(|(ignores, key)| {
        let choose = choose.clone();
        Choice::new(
            i18n::text(key, cx),
            is_ignored == ignores,
            move |window, cx| choose(ignores, window, cx),
        )
    });
    let name = i18n::text("new_address.setting", cx);
    FormRow::new(name.clone(), Choices::new(id, name, answers))
}

/// What is to be saved before the answer is carried out.
pub struct Wish {
    profile_ids: Vec<ProfileId>,
    route_ids: Vec<RouteId>,
}

impl Wish {
    pub async fn save(self, core: &CoreLink) -> Result<(), CommandError> {
        if !self.profile_ids.is_empty() {
            let request = ProfileBulkUpdate {
                profile_ids: self.profile_ids,
                set_ignores_new_address: Some(true),
                ..ProfileBulkUpdate::default()
            };
            core.call(request).await?;
        }
        for route_id in self.route_ids {
            let request = RouteUpdate {
                route_id,
                name: None,
                way: None,
                password: None,
                ignores_new_address: Some(true),
            };
            core.call(request).await?;
        }
        Ok(())
    }
}

impl Changed {
    pub fn new(route_ids: Vec<RouteId>) -> Self {
        Self {
            route_ids,
            ignored_for: None,
            answered_for: None,
            has_asked: false,
        }
    }

    fn is_mine(&self, (_, new): &Change) -> bool {
        self.route_ids.contains(&new.route_id)
    }

    /// Whom the window names, in the order of their names.
    fn named(&self, cx: &App) -> Vec<Change> {
        let news = if let Some(ids) = &self.answered_for {
            changes(cx).filter(|(id, _)| ids.contains(id)).collect()
        } else {
            let news = unheard(cx).into_iter();
            named(news.filter(|change| self.is_mine(change)).collect())
        };
        in_names_order(news, cx)
    }

    pub fn ids(&self, cx: &App) -> Vec<ProfileId> {
        self.named(cx).into_iter().map(|(id, _)| id).collect()
    }

    /// Each with those of the named profiles that go through it.
    pub fn by_way(&self, cx: &App) -> Vec<(RouteId, Vec<ProfileId>)> {
        let mut ways: Vec<(RouteId, Vec<ProfileId>)> = Vec::new();
        for (id, new) in self.named(cx) {
            if let Some((_, ids)) = ways.iter_mut().find(|(way, _)| *way == new.route_id) {
                ids.push(id);
            } else {
                ways.push((new.route_id, vec![id]));
            }
        }
        ways
    }

    pub fn needs_restart(&self, cx: &App) -> bool {
        self.named(cx).iter().any(|(_, new)| !new.fits)
    }

    /// Whatever the answer is, the person has heard now all these proxies have to say. `None`:
    /// there is nothing to save.
    pub fn take_answer(&mut self, cx: &mut App) -> Option<Wish> {
        let now = cx.background_executor().now();
        let ways = self.by_way(cx);
        let said: Vec<Change> = changes(cx).filter(|it| self.is_mine(it)).collect();
        let (route_ids, profile_ids): (Vec<_>, Vec<_>) = ways.into_iter().unzip();
        let profile_ids = profile_ids.concat();
        self.answered_for = Some(profile_ids.clone());
        let alarm = cx.global_mut::<Alarm>();
        alarm.heard.answer(&said, now);
        // The tick may have been taken away since an answer that came to nothing.
        alarm.ignored.retain(|id| !profile_ids.contains(id));
        let wish = |profile_ids, route_ids| {
            Some(Wish {
                profile_ids,
                route_ids,
            })
        };
        match self.ignored_for? {
            Scope::Session => {
                alarm.ignored.extend(profile_ids);
                // The rows of the list do not tell of it any more.
                let profiles = Ui::global(cx).profiles.clone();
                profiles.update(cx, |_, cx| cx.notify());
                None
            }
            Scope::Profiles => wish(profile_ids, Vec::new()),
            Scope::Proxies => wish(Vec::new(), route_ids),
        }
    }

    pub fn says(&self, work: Option<Answer>, cx: &App) -> Says {
        let named = self.named(cx);
        let ids: Vec<ProfileId> = named.iter().map(|(id, _)| *id).collect();
        let mut route_ids: Vec<RouteId> = named.iter().map(|(_, new)| new.route_id).collect();
        route_ids.sort_unstable();
        route_ids.dedup();
        let is_one = route_ids.len() == 1;
        let fits = named.iter().all(|(_, new)| new.fits);

        let latest = named.iter().max_by_key(|(_, new)| new.since);
        let address = latest.filter(|_| is_one).map(|(_, new)| {
            let place = new.now.place.as_ref().map(|place| words::place(place, cx));
            let ip = SharedString::from(new.now.ip.to_string());
            let address: Vec<_> = std::iter::once(ip).chain(place).collect();
            i18n::text_with("new_address.now", "address", &address.join(", "), cx)
        });
        let unfit = |key| (!fits).then(|| i18n::text(key, cx));
        let online = naming("new_address.online", &ids, cx);
        let work = reopening(work, ids.len(), cx);
        // The browsers are about to close, and there is nothing to decide any more.
        let rest = work.is_none().then_some(online);
        let rest = rest.map(|online| sentences([unfit("new_address.restart_helps"), Some(online)]));
        let now = sentences([address, unfit("new_address.unfit")]);
        Says {
            tile: (Icon::Refresh, if fits { Tone::Mint } else { Tone::Peach }),
            title: i18n::text(
                if is_one {
                    "new_address.title"
                } else {
                    "new_address.title_many"
                },
                cx,
            ),
            profiles: ids.len(),
            main: work.or(Some(now).filter(|now| !now.is_empty())),
            rest,
            offers: Self::offers(fits, ids.len(), route_ids.len()),
            route_ids,
            tick: i18n::text("new_address.ignore", cx),
            is_ticked: self.ignored_for.is_some(),
        }
    }

    fn offers(fits: bool, profiles: usize, proxies: usize) -> Vec<Vec<Offer>> {
        let go_on = |look| Offer {
            id: "broken-go-on",
            label: "new_address.go_on",
            look,
            press: Press::Answer(Answer::Leave),
        };
        let restart = Offer {
            id: "broken-restart",
            label: "new_address.restart",
            look: ActionLook::Main,
            press: Press::Answer(Answer::Restart),
        };
        let first = if fits {
            vec![go_on(ActionLook::Main)]
        } else {
            vec![go_on(ActionLook::Quiet), restart]
        };
        vec![first, Offer::elsewhere(profiles, proxies)]
    }

    /// For what to ignore it, once the person wants to.
    pub fn scopes(
        &self,
        says: &Says,
        choose: impl Fn(Scope, &mut App) + Clone + 'static,
        cx: &App,
    ) -> Option<Div> {
        let chosen = self.ignored_for?;
        let which = |one, many, count| if count == 1 { one } else { many };
        let answers = [
            (Scope::Session, "new_address.for_session"),
            (
                Scope::Profiles,
                which(
                    "new_address.for_profile",
                    "new_address.for_profiles",
                    says.profiles,
                ),
            ),
            (
                Scope::Proxies,
                which(
                    "new_address.for_proxy",
                    "new_address.for_proxies",
                    says.route_ids.len(),
                ),
            ),
        ];
        let answers = answers.map(|(scope, key)| {
            let choose = choose.clone();
            Choice::new(i18n::text(key, cx), scope == chosen, move |_, cx| {
                choose(scope, cx);
            })
        });
        let name = i18n::text("new_address.scope", cx);
        let scopes = Choices::new("broken-scope", name, answers).wide().tight();
        Some(div().flex().child(scopes))
    }
}

/// One after another.
fn sentences(parts: [Option<SharedString>; 2]) -> SharedString {
    let parts: Vec<SharedString> = parts.into_iter().flatten().collect();
    parts.join(" ").into()
}
