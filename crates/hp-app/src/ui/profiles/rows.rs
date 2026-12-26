//! Which profiles the list shows and in what order.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

use hp_domain::extension::ExtensionSet;
use hp_domain::profile::{ProfileCard, RunState};
use hp_domain::query::{Now, ProfileQuery, Subject};
use hp_domain::session::SessionState;
use hp_domain::settings::ListOrder;
use hp_domain::text::natural_key;
use hp_domain::{Clock as _, ExtensionId, GroupId, ProfileId, RouteId, StageId, SystemClock};

use super::store::Lists;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    All,
    Group(GroupId),
    /// Profiles without a group.
    Loose,
    Bin,
}

impl Tab {
    fn holds(self, card: &ProfileCard) -> bool {
        match self {
            Self::All | Self::Bin => true,
            Self::Group(id) => card.group_id == Some(id),
            Self::Loose => card.group_id.is_none(),
        }
    }
}

/// Places in a list of profiles that does not change under them.
#[derive(Debug, Clone, Default)]
pub struct Rows {
    cards: Arc<Vec<ProfileCard>>,
    order: Vec<usize>,
    /// Those the profiles are in.
    groups: Vec<GroupId>,
    stages: Vec<StageId>,
    has_tags: bool,
}

/// What the search calls the things of a profile that live on other pages.
#[derive(Default)]
pub struct Names {
    pub proxies: HashMap<RouteId, String>,
    pub extensions: HashMap<ExtensionId, String>,
    pub sets: Vec<ExtensionSet>,
}

impl Names {
    fn extensions_of(&self, card: &ProfileCard) -> Vec<&str> {
        let all = card.extensions.all(&self.sets).into_iter();
        all.filter_map(|id| self.extensions.get(&id).map(String::as_str))
            .collect()
    }
}

/// Each of them once.
fn once<T: Eq + Hash>(all: impl Iterator<Item = T>) -> Vec<T> {
    all.collect::<HashSet<_>>().into_iter().collect()
}

impl Rows {
    /// Compares and searches thousands of names: call it away from the window.
    pub fn choose(
        lists: &Lists,
        names: &Names,
        tab: Tab,
        query: &ProfileQuery,
        by: ListOrder,
    ) -> Self {
        let cards = Arc::clone(match tab {
            Tab::Bin => &lists.bin,
            _ => &lists.profiles,
        });
        let unix_ms = SystemClock.now_ms();
        let now = Now {
            unix_ms,
            utc_offset_ms: hp_platform::os::utc_offset_ms(unix_ms),
        };
        let wanted = |card: &ProfileCard| {
            let extensions = names.extensions_of(card);
            let subject = Subject {
                extensions: &extensions,
                card,
                group: card
                    .group_id
                    .and_then(|id| Some(lists.group(id)?.name.as_str())),
                stage: card
                    .stage_id
                    .and_then(|id| Some(lists.stage(id)?.name.as_str())),
                route: names.proxies.get(&card.route_id).map(String::as_str),
                state: lists
                    .session(card.id)
                    .map_or(RunState::Stopped, SessionState::run_state),
            };
            tab.holds(card) && query.matches(&subject, now)
        };
        let mut order: Vec<usize> = (0..cards.len()).filter(|&ix| wanted(&cards[ix])).collect();
        order.sort_by_cached_key(|&ix| {
            let card = &cards[ix];
            let place = |stage| {
                lists
                    .stages
                    .iter()
                    .position(|other| Some(other.id) == stage)
            };
            // The bin shows what was thrown away last first; elsewhere the pinned come first.
            let thrown_away = card.deleted_at.map(std::cmp::Reverse);
            let chosen = match by {
                ListOrder::Name => 0,
                // What has never been opened comes last.
                ListOrder::Launched => -card.last_launch_at.unwrap_or_default(),
                ListOrder::Created => -card.created_at,
                ListOrder::Stage => place(card.stage_id)
                    .and_then(|place| i64::try_from(place).ok())
                    .unwrap_or(i64::MAX),
            };
            let name = natural_key(card.name.as_str());
            (thrown_away, !card.pinned, chosen, name)
        });
        let shown = || order.iter().map(|&ix| &cards[ix]);
        Self {
            groups: once(shown().filter_map(|card| card.group_id)),
            stages: once(shown().filter_map(|card| card.stage_id)),
            has_tags: shown().any(|card| !card.tags.is_empty()),
            cards,
            order,
        }
    }

    /// The groups the profiles are in.
    pub fn groups(&self) -> &[GroupId] {
        &self.groups
    }

    /// The stages the profiles are at.
    pub fn stages(&self) -> &[StageId] {
        &self.stages
    }

    pub fn has_tags(&self) -> bool {
        self.has_tags
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn get(&self, ix: usize) -> Option<&ProfileCard> {
        self.cards.get(*self.order.get(ix)?)
    }

    pub fn ids(&self) -> impl Iterator<Item = ProfileId> + '_ {
        self.order.iter().map(|&ix| self.cards[ix].id)
    }

    pub fn place_of(&self, id: ProfileId) -> Option<usize> {
        self.ids().position(|other| other == id)
    }
}
