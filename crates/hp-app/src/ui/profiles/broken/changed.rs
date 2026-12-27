//! What the window says when proxies show other addresses of the same country and pages go on, and
//! where that is ignored.

use std::collections::HashSet;

use gpui_kit::{App, SharedString, Window};
use hp_domain::command::profiles::ProfileBulkUpdate;
use hp_domain::command::routes::RouteUpdate;
use hp_domain::error::CommandError;
use hp_domain::{ProfileId, RouteId};
use hp_ui::components::action::ActionLook;
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::FormRow;
use hp_ui::{Icon, Tone};

use super::news::{Change, named};
use super::window::{Answer, Offer, Press, Says, Work, in_names_order, naming};
use super::{Alarm, Said, Taken};
use crate::ui::core_link::CoreLink;
use crate::ui::profiles::entries;
use crate::ui::proxies::words;
use crate::ui::{Ui, i18n};

/// Proxies that show another address now. Their number does not grow while the window is open.
pub struct Changed {
    pub route_ids: Vec<RouteId>,
    /// For what the person wants to hear nothing of it any more.
    pub ignored_for: Option<Scope>,
    /// What the answers of this window have silenced. If nothing has come of them, the question
    /// stands all the same.
    silenced: HashSet<Silence>,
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

impl Scope {
    fn silences(self, by_way: &[(RouteId, Vec<ProfileId>)]) -> HashSet<Silence> {
        let ids = by_way.iter().flat_map(|(_, ids)| ids);
        match self {
            Self::Session => ids.map(|id| Silence::Session(*id)).collect(),
            Self::Profiles => ids.map(|id| Silence::Profile(*id)).collect(),
            Self::Proxies => by_way.iter().map(|(way, _)| Silence::Proxy(*way)).collect(),
        }
    }
}

/// Of whom the person wants to hear no new addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Silence {
    /// Of an open profile, until it closes.
    Session(ProfileId),
    Profile(ProfileId),
    Proxy(RouteId),
}

/// What keeps the person from hearing of this profile and its proxy. The core tells of them all the
/// same.
fn silences(id: ProfileId, route_id: RouteId, cx: &App) -> impl Iterator<Item = Silence> + use<> {
    let profile = entries::lists(cx).profile(id);
    let profile = profile.is_some_and(|card| card.ignores_new_address);
    let proxy = Ui::global(cx).proxies.read(cx).card(route_id);
    let proxy = proxy.is_some_and(|card| card.ignores_new_address);
    let session = cx.global::<Alarm>().ignored.contains(&id);
    let silences = [
        session.then_some(Silence::Session(id)),
        profile.then_some(Silence::Profile(id)),
        proxy.then_some(Silence::Proxy(route_id)),
    ];
    silences.into_iter().flatten()
}

fn changes(cx: &App) -> impl Iterator<Item = Change> + '_ {
    let all = entries::lists(cx).new_addresses.iter();
    all.map(|(id, new)| (*id, new.clone()))
}

/// What the person wants to hear of and has not yet.
pub fn unheard(cx: &App) -> Vec<Change> {
    news(&HashSet::new(), cx)
}

/// The same in spite of these silences. While the traffic of a profile is stopped, that is all there
/// is to say of it.
fn news(in_spite_of: &HashSet<Silence>, cx: &App) -> Vec<Change> {
    let cuts = &entries::lists(cx).cuts;
    let heard = &cx.global::<Alarm>().heard;
    let is_news = |change: &Change| {
        let (id, new) = change;
        let mut silences = silences(*id, new.route_id, cx);
        !cuts.contains_key(id)
            && heard.is_new(change)
            && silences.all(|silence| in_spite_of.contains(&silence))
    };
    changes(cx).filter(is_news).collect()
}

/// For the row of a profile whose browser no longer fits its address.
pub fn restart_line(id: ProfileId, cx: &App) -> Option<SharedString> {
    let new = entries::lists(cx).new_addresses.get(&id)?;
    let is_told = !new.fits && silences(id, new.route_id, cx).next().is_none();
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

/// What is to be saved before the answer is carried out: that new addresses are ignored there, or
/// that they are told again.
pub struct Wish {
    ignores: bool,
    profile_ids: Vec<ProfileId>,
    route_ids: Vec<RouteId>,
}

impl Wish {
    /// What lasts no longer than a session is done at once. `None`: that was all.
    fn take(ignores: bool, silences: HashSet<Silence>, cx: &mut App) -> Option<Self> {
        let mut wish = Self {
            ignores,
            profile_ids: Vec::new(),
            route_ids: Vec::new(),
        };
        let mut sessions = Vec::new();
        for silence in silences {
            match silence {
                Silence::Session(id) => sessions.push(id),
                Silence::Profile(id) => wish.profile_ids.push(id),
                Silence::Proxy(id) => wish.route_ids.push(id),
            }
        }
        if !sessions.is_empty() {
            let quiet = &mut cx.global_mut::<Alarm>().ignored;
            if ignores {
                quiet.extend(sessions);
            } else {
                quiet.retain(|id| !sessions.contains(id));
            }
            // The rows of the list tell of it.
            let profiles = Ui::global(cx).profiles.clone();
            profiles.update(cx, |_, cx| cx.notify());
        }
        let is_lasting = !wish.profile_ids.is_empty() || !wish.route_ids.is_empty();
        is_lasting.then_some(wish)
    }

    pub async fn save(self, core: &CoreLink) -> Result<(), CommandError> {
        let ignores = Some(self.ignores);
        if !self.profile_ids.is_empty() {
            let request = ProfileBulkUpdate {
                profile_ids: self.profile_ids,
                set_ignores_new_address: ignores,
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
                ignores_new_address: ignores,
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
            silenced: HashSet::new(),
            has_asked: false,
        }
    }

    fn is_mine(&self, (_, new): &Change) -> bool {
        self.route_ids.contains(&new.route_id)
    }

    /// Whom the window names, in the order of their names.
    fn named(&self, work: Option<&Work>, cx: &App) -> Vec<Change> {
        let named = if let Some(work) = work {
            // They have answered, so to them it is no news any more.
            let answered = changes(cx).filter(|(id, _)| work.ids.contains(id));
            answered.filter(|change| self.is_mine(change)).collect()
        } else {
            let news = news(&self.silenced, cx).into_iter();
            named(news.filter(|change| self.is_mine(change)).collect())
        };
        in_names_order(named, cx)
    }

    pub fn ids(&self, work: Option<&Work>, cx: &App) -> Vec<ProfileId> {
        let named = self.named(work, cx).into_iter();
        named.map(|(id, _)| id).collect()
    }

    /// Each with those of the named profiles that go through it.
    fn by_way(&self, cx: &App) -> Vec<(RouteId, Vec<ProfileId>)> {
        let mut ways: Vec<(RouteId, Vec<ProfileId>)> = Vec::new();
        for (id, new) in self.named(None, cx) {
            if let Some((_, ids)) = ways.iter_mut().find(|(way, _)| *way == new.route_id) {
                ids.push(id);
            } else {
                ways.push((new.route_id, vec![id]));
            }
        }
        ways
    }

    /// Whether a browser it asks about does not fit its address.
    pub fn needs_restart(&self, cx: &App) -> bool {
        self.named(None, cx).iter().any(|(_, new)| !new.fits)
    }

    /// Whatever the answer is, the person has heard now all these proxies have to say.
    pub fn take_answer(&mut self, cx: &mut App) -> Taken {
        let now = cx.background_executor().now();
        let by_way = self.by_way(cx);
        let said: Vec<Change> = changes(cx).filter(|it| self.is_mine(it)).collect();
        let told = cx.global_mut::<Alarm>().heard.answer(&said, now);
        let wanted = self.ignored_for.map(|scope| scope.silences(&by_way));
        let wanted = wanted.unwrap_or_default();
        // An answer that came to nothing has left them, and the person has thought better of it.
        let mut unwanted = HashSet::new();
        for (way, ids) in &by_way {
            unwanted.extend(ids.iter().flat_map(|id| silences(*id, *way, cx)));
        }
        unwanted.retain(|silence| !wanted.contains(silence));
        self.silenced.extend(&wanted);
        let wishes = [(false, unwanted), (true, wanted)];
        let wishes = wishes.map(|(ignores, silences)| Wish::take(ignores, silences, cx));
        Taken {
            by_way,
            wishes: wishes.into_iter().flatten().collect(),
            said: Said::Addresses(told),
        }
    }

    pub fn says(&self, work: Option<&Work>, cx: &App) -> Says {
        let named = self.named(work, cx);
        let ids: Vec<ProfileId> = named.iter().map(|(id, _)| *id).collect();
        let mut route_ids: Vec<RouteId> = named.iter().map(|(_, new)| new.route_id).collect();
        route_ids.sort_unstable();
        route_ids.dedup();
        let is_one = route_ids.len() == 1;
        let fits = named.iter().all(|(_, new)| new.fits);

        let latest = named.iter().max_by_key(|(_, new)| new.since);
        let address = latest.filter(|_| is_one).map(|(_, new)| {
            let place = new.now.place.as_ref().map(|place| words::place(place, cx));
            let ip = new.now.ip.to_string();
            let address: Vec<_> = std::iter::once(ip.into()).chain(place).collect();
            i18n::text_with("new_address.now", "address", &address.join(", "), cx)
        });
        let unfit = (!fits).then(|| i18n::text("new_address.unfit", cx));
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
            facts: address.into_iter().chain(unfit).collect(),
            whom: naming("new_address.online", &ids, cx),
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
    ) -> Option<Choices> {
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
        Some(Choices::new("broken-scope", name, answers).tight())
    }
}
