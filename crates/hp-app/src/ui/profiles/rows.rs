//! Which profiles the list shows and in what order.

use std::collections::HashMap;
use std::sync::Arc;

use hp_domain::profile::{ProfileCard, RunState};
use hp_domain::query::{Now, ProfileQuery, Subject};
use hp_domain::session::SessionState;
use hp_domain::settings::ListOrder;
use hp_domain::text::natural_key;
use hp_domain::{Clock as _, GroupId, ProfileId, RouteId, SystemClock};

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
}

impl Rows {
    /// Compares and searches thousands of names: call it away from the window.
    pub fn choose(
        lists: &Lists,
        proxies: &HashMap<RouteId, String>,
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
            let subject = Subject {
                card,
                group: card
                    .group_id
                    .and_then(|id| Some(lists.group(id)?.name.as_str())),
                stage: card
                    .stage_id
                    .and_then(|id| Some(lists.stage(id)?.name.as_str())),
                route: proxies.get(&card.route_id).map(String::as_str),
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
        Self { cards, order }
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
