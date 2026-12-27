//! Of which new addresses the person hears, and when. Knows nothing of windows, and is told the
//! time.

use std::collections::HashSet;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use hp_domain::session::NewAddress;
use hp_domain::{ProfileId, RouteId};

/// News that comes within this time is told together: a provider moves many proxies at once.
const GATHERS: Duration = Duration::from_secs(5);
/// Nobody wants to be asked again right after an answer, and pages go on.
const PAUSE: Duration = Duration::from_mins(5);
/// The same when a browser does not fit its address any more. In this time the guards of all
/// profiles of a proxy have looked.
const PAUSE_WHEN_UNFIT: Duration = Duration::from_mins(1);

/// A profile and the address its proxy shows now.
pub type Change = (ProfileId, NewAddress);

/// Who has been told of an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Told {
    /// Nothing changes for the browsers, so one word is enough for all profiles of the proxy.
    Proxy(RouteId, IpAddr),
    /// The browser does not fit the address, and others may.
    Profile(ProfileId, IpAddr),
}

impl Told {
    fn of((id, new): &Change) -> Self {
        if new.fits {
            Self::Proxy(new.route_id, new.now.ip)
        } else {
            Self::Profile(*id, new.now.ip)
        }
    }
}

/// What the person has heard.
#[derive(Debug, Default)]
pub struct Heard {
    told: HashSet<Told>,
    /// Since when there is something they have not heard.
    first_at: Option<Instant>,
    answered_at: Option<Instant>,
}

impl Heard {
    pub fn is_new(&self, change: &Change) -> bool {
        !self.told.contains(&Told::of(change))
    }

    /// When the window comes with these, all of which are new. `None`: there are none.
    pub fn comes_at(&mut self, news: &[Change], now: Instant) -> Option<Instant> {
        if news.is_empty() {
            self.first_at = None;
            return None;
        }
        let gathered = *self.first_at.get_or_insert(now) + GATHERS;
        let pause = if news.iter().all(|(_, new)| new.fits) {
            PAUSE
        } else {
            PAUSE_WHEN_UNFIT
        };
        let rested = self.answered_at.map(|at| at + pause);
        Some(rested.map_or(gathered, |rested| rested.max(gathered)))
    }

    /// The person has answered to a window whose proxies had this to say. Tells what of it was new
    /// to them.
    pub fn answer<'a>(
        &mut self,
        said: impl IntoIterator<Item = &'a Change>,
        now: Instant,
    ) -> Vec<Told> {
        self.answered_at = Some(now);
        let said = said.into_iter().map(Told::of);
        said.filter(|told| self.told.insert(*told)).collect()
    }

    /// Nothing has come of the answer to these.
    pub fn take_back(&mut self, told: &[Told]) {
        self.told.retain(|it| !told.contains(it));
    }

    /// What was said of a proxy ends with its last open profile, and what was said of a browser
    /// with that browser: the one that opens instead of it may fit another address.
    pub fn forget(&mut self, runs: impl Fn(ProfileId) -> bool, is_used: impl Fn(RouteId) -> bool) {
        self.told.retain(|told| match told {
            Told::Proxy(id, _) => is_used(*id),
            Told::Profile(id, _) => runs(*id),
        });
    }
}

/// Whom the window names: those a restart helps, and only if there are none everybody.
pub fn named(mut news: Vec<Change>) -> Vec<Change> {
    if news.iter().any(|(_, new)| !new.fits) {
        news.retain(|(_, new)| !new.fits);
    }
    news
}

#[cfg(test)]
mod tests {
    use hp_domain::session::Address;

    use super::*;

    fn change(id: ProfileId, route_id: RouteId, last: u8, fits: bool) -> Change {
        let address = |last| Address {
            ip: [198, 51, 100, last].into(),
            place: None,
        };
        let new = NewAddress {
            since: 0,
            route_id,
            was: address(1),
            now: address(last),
            fits,
        };
        (id, new)
    }

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    #[test]
    fn the_window_waits_a_little_for_what_comes_with_the_first_news() {
        let (mut heard, start) = (Heard::default(), Instant::now());
        let one = change(ProfileId::new(), RouteId::new(), 2, true);
        let other = change(ProfileId::new(), RouteId::new(), 3, false);
        assert_eq!(heard.comes_at(&[], start), None);
        let comes_at = start + seconds(5);
        let both = [one, other];
        assert_eq!(heard.comes_at(&both[..1], start), Some(comes_at));
        let later = start + seconds(4);
        assert_eq!(heard.comes_at(&both, later), Some(comes_at));
        // It was over before the window came, so the next one is the first again.
        assert_eq!(heard.comes_at(&[], later), None);
        assert_eq!(heard.comes_at(&both, later), Some(later + seconds(5)));
    }

    #[test]
    fn after_an_answer_there_is_a_pause_and_a_shorter_one_when_a_browser_does_not_fit() {
        let (mut heard, start) = (Heard::default(), Instant::now());
        let (profile, route) = (ProfileId::new(), RouteId::new());
        heard.answer(&[change(profile, route, 2, true)], start);
        let now = start + seconds(10);
        let fits = [change(profile, route, 3, true)];
        assert_eq!(heard.comes_at(&fits, now), Some(start + seconds(300)));
        let unfit = [fits[0].clone(), change(profile, route, 4, false)];
        assert_eq!(heard.comes_at(&unfit, now), Some(start + seconds(60)));
        // What comes long after the pause is gathered like the first.
        let mut heard = Heard::default();
        heard.answer(&[], start);
        let now = start + seconds(1000);
        assert_eq!(heard.comes_at(&unfit, now), Some(now + seconds(5)));
    }

    #[test]
    fn an_address_that_fits_is_told_once_for_all_profiles_of_the_proxy() {
        let mut heard = Heard::default();
        let (one, other, route) = (ProfileId::new(), ProfileId::new(), RouteId::new());
        let first = change(one, route, 2, true);
        assert!(heard.is_new(&first));
        heard.answer([&first], Instant::now());
        assert!(!heard.is_new(&first));
        assert!(
            !heard.is_new(&change(other, route, 2, true)),
            "noticed later"
        );
        assert!(
            heard.is_new(&change(one, route, 3, true)),
            "another address"
        );
        assert!(
            heard.is_new(&change(other, RouteId::new(), 2, true)),
            "another proxy"
        );
        // A browser that does not fit is another matter.
        let unfit = change(other, route, 2, false);
        assert!(heard.is_new(&unfit));
        heard.answer([&unfit], Instant::now());
        assert!(!heard.is_new(&unfit));
        assert!(heard.is_new(&change(one, route, 2, false)));
    }

    #[test]
    fn an_answer_that_comes_to_nothing_takes_back_only_what_was_new_with_it() {
        let mut heard = Heard::default();
        let (id, route) = (ProfileId::new(), RouteId::new());
        let said = [change(id, route, 2, true), change(id, route, 3, false)];
        heard.answer(&said[..1], Instant::now());
        let new = heard.answer(&said, Instant::now());
        heard.take_back(&new);
        assert_eq!(said.each_ref().map(|it| heard.is_new(it)), [false, true]);
    }

    #[test]
    fn what_was_told_is_forgotten_with_the_browser_and_the_last_one_of_the_proxy() {
        let mut heard = Heard::default();
        let (id, route) = (ProfileId::new(), RouteId::new());
        let said = [change(id, route, 2, true), change(id, route, 3, false)];
        heard.answer(&said, Instant::now());
        heard.forget(|_| true, |_| true);
        assert!(!said.iter().any(|change| heard.is_new(change)));
        heard.forget(|_| false, |used| used == route);
        assert_eq!(said.each_ref().map(|it| heard.is_new(it)), [false, true]);
        heard.forget(|_| true, |_| false);
        assert!(heard.is_new(&said[0]));
    }

    #[test]
    fn if_a_browser_does_not_fit_only_such_ones_are_named() {
        let route = RouteId::new();
        let ids = [ProfileId::new(), ProfileId::new(), ProfileId::new()];
        let news = |fits: [bool; 3]| {
            let news = ids.iter().zip(fits);
            named(news.map(|(id, fits)| change(*id, route, 2, fits)).collect())
        };
        let ids_of = |news: Vec<Change>| news.into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        assert_eq!(ids_of(news([true, true, true])), ids);
        assert_eq!(ids_of(news([true, false, false])), ids[1..]);
    }
}
