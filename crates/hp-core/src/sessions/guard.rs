//! Looks after the way of every open profile. When its proxy breaks off, or lets everything
//! through past its server, nothing goes out of the profile any more: until the way is as it
//! was, or until the person says how to go on.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::Duration;

use hp_domain::ProfileId;
use hp_domain::RouteId;
use hp_domain::route::{HopProblem, NetProblem, Place, Way};
use hp_domain::session::{Address, Cut, CutReason, LaunchProblem, NewAddress, SessionState};
use hp_platform::net::way_out;
use hp_platform::sync::lock;
use serde::{Deserialize, Serialize};
use tokio::time::{Instant, sleep};

use super::{Entry, SessionsService, gate};
use crate::checks::REMEMBERED_MS;
use crate::network::Entrance;

/// The first look comes soon: what a launch knows of a proxy may be a few minutes old.
const FIRST_LOOK_IN: Duration = Duration::from_secs(3);
/// How often the address is looked at, as long as pages use the network.
const LOOKS_EVERY: Duration = Duration::from_secs(60);
/// The same for a program on this computer: one press switches it off, and not every one of them
/// breaks its connections then.
const LOOKS_OFTEN: Duration = Duration::from_secs(5);
/// One connection that fails may be a hiccup of the proxy.
const HICCUP: Duration = Duration::from_secs(1);
/// Between two looks at the same trouble.
const BREATH: Duration = Duration::from_secs(5);
/// A proxy elsewhere gets so many more chances, with these pauses before them. Nothing goes past
/// it while it is away, and most come back at once.
const CHANCES: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(5)];
/// How long it waits before each next look whether a broken way is back. The last one repeats.
const RETRIES: [Duration; 4] = [
    Duration::from_secs(3),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(20),
];
/// So many times nobody could tell where the profile goes online from: the person decides.
const RIDDLES: u32 = 3;

/// What sites have seen of the way when the profile opened.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub ip: Option<IpAddr>,
    pub place: Option<Place>,
    /// The browser names it in calls, whatever address it has later.
    #[serde(default)]
    pub is_told: bool,
    /// The address of this computer in its own network. A VPN that breaks off takes it along.
    #[serde(default)]
    pub own: Option<IpAddr>,
    /// The way is only a program of this computer or of the home network, or a VPN of the
    /// computer.
    #[serde(default = "nobody_knows")]
    pub is_near: bool,
    /// It shows one address after another.
    #[serde(default)]
    pub is_changing: bool,
}

/// An earlier version has not written it down, and it is better to look too often.
fn nobody_knows() -> bool {
    true
}

/// Where the profile leads out now.
#[derive(Debug, PartialEq, Eq)]
enum Look {
    /// With the address, unless that is another one every time.
    Same(Option<IpAddr>),
    Broken(CutReason),
    /// The services that tell it do not answer.
    Unknown,
    /// This computer has no network, and that says nothing of the way.
    Offline,
}

/// The way of one open profile.
struct Guard<'a> {
    sessions: &'a SessionsService,
    id: ProfileId,
    entrance: &'a Entrance,
    seen: &'a Seen,
    is_tor: bool,
    is_near: bool,
    known: Mutex<Known>,
}

/// What the way may show.
struct Known {
    /// The address of the start, and others of the same country.
    places: HashMap<IpAddr, Option<Place>>,
    /// The one it has shown last.
    last: Option<IpAddr>,
    is_changing: bool,
}

impl SessionsService {
    /// Does not end. `is_found`: the browser has outlived the program, and nobody knows what
    /// has become of its way meanwhile.
    pub(super) async fn guard(
        &self,
        id: ProfileId,
        entrance: &Entrance,
        seen: &Seen,
        is_found: bool,
    ) {
        let parts = &self.inner.parts;
        let way = parts.store.routes().get(entrance.record.route_id).await;
        let way = way.map(|card| card.way);
        // It may have been switched off since, or on.
        let is_near = seen.is_near
            || match &way {
                Ok(way) => parts.checks.is_near(way).await,
                Err(_) => false,
            };
        let guard = Guard {
            sessions: self,
            id,
            entrance,
            seen,
            is_tor: matches!(way, Ok(Way::Tor(_))),
            is_near,
            known: Mutex::new(Known {
                places: seen
                    .ip
                    .map(|ip| (ip, seen.place.clone()))
                    .into_iter()
                    .collect(),
                last: seen.ip,
                is_changing: seen.is_changing,
            }),
        };
        let every = if is_near { LOOKS_OFTEN } else { LOOKS_EVERY };
        let may_lead_elsewhere = is_near || guard.is_straight() && !guard.is_at_home();
        guard.stand(every, is_found && may_lead_elsewhere).await;
    }
}

impl Guard<'_> {
    async fn stand(&self, every: Duration, mut is_unsure: bool) {
        if is_unsure {
            self.entrance.shut().await;
        }
        let mut next = FIRST_LOOK_IN;
        let mut riddles = 0;
        loop {
            let mut is_elsewhere = false;
            if !is_unsure {
                tokio::select! {
                    () = self.entrance.is_in_trouble() => {}
                    () = self.seems_elsewhere(next, every) => is_elsewhere = true,
                }
                next = every;
                // Its process alone has fallen over, and the computer is where it was. The entrance
                // makes sure of the address by itself.
                let is_at_home = self.is_straight() && !self.is_near && self.is_at_home();
                if self.entrance.is_unsure() && is_at_home {
                    self.entrance.open_again(self.seen.ip).await;
                    continue;
                }
            }
            is_unsure |= self.begins_anew().await;
            let look = if is_elsewhere {
                if self.is_near {
                    // Somebody has switched it off, more likely than not. First shut, then look.
                    self.entrance.shut().await;
                    is_unsure = true;
                }
                self.look_closely().await
            } else {
                self.look_calmly().await
            };
            match look {
                Look::Same(ip) => {
                    self.entrance.open_again(ip).await;
                    (is_unsure, riddles) = (false, 0);
                }
                Look::Broken(why) => {
                    self.cut(why).await;
                    (is_unsure, riddles) = (false, 0);
                }
                Look::Unknown => {
                    riddles += 1;
                    // Nothing goes out meanwhile, and that may last for ever.
                    let is_shut = is_unsure
                        || self.is_near
                        || self.is_straight()
                        || self.entrance.is_unsure();
                    if riddles >= RIDDLES && is_shut {
                        self.cut(CutReason::Unclear).await;
                        (is_unsure, riddles) = (false, 0);
                    }
                }
                Look::Offline => {}
            }
            sleep(BREATH).await;
        }
    }

    /// Without a proxy a VPN that has broken off, or has another address, ends the way. The next
    /// one is shut, and has to be looked through.
    async fn begins_anew(&self) -> bool {
        let has_moved = self.entrance.has_moved() && way_out().is_some();
        if has_moved {
            self.entrance.begin_anew().await;
        }
        has_moved
    }

    fn is_straight(&self) -> bool {
        self.entrance.record.route_id == RouteId::DIRECT
    }

    fn is_at_home(&self) -> bool {
        self.seen.own.is_some() && self.seen.own == way_out()
    }

    /// Glances at the address again and again while pages use the network. Ends when it is not
    /// the one the profile has opened with.
    async fn seems_elsewhere(&self, first: Duration, every: Duration) {
        // Tor changes its address by itself all the time, and never lets anything past it.
        if self.is_tor {
            return std::future::pending().await;
        }
        let mut traffic = 0;
        let mut pause = first;
        loop {
            sleep(pause).await;
            pause = every;
            let now = self.entrance.traffic();
            // Without pages at work there is nothing anybody could see, and what nobody knew at
            // the start is not compared with anything.
            if std::mem::replace(&mut traffic, now) == now || self.seen.ip.is_none() {
                continue;
            }
            let checks = &self.sessions.inner.parts.checks;
            let ip = checks.glance(self.entrance).await.ok();
            let ip = ip.and_then(|report| report.ip());
            let is_other = match ip {
                Some(ip) => !self.recognizes(ip) && !self.goes_on_changing(ip).await,
                // A silent service is no news, and a broken proxy tells of itself.
                None => false,
            };
            if is_other {
                return;
            }
        }
    }

    /// Nobody is disturbed for a hiccup, or because the computer itself is offline.
    async fn look_calmly(&self) -> Look {
        sleep(HICCUP).await;
        let mut look = self.look().await;
        for pause in CHANCES {
            let is_away = matches!(look, Look::Broken(CutReason::Proxy { .. }));
            if self.is_near || !is_away {
                break;
            }
            sleep(pause).await;
            look = self.look().await;
        }
        look
    }

    async fn look(&self) -> Look {
        if way_out().is_none() {
            return Look::Offline;
        }
        let parts = &self.sessions.inner.parts;
        // Most of the time one short question is enough.
        if let Ok(report) = parts.checks.glance(self.entrance).await {
            if let Some(HopProblem { hop, problem }) = report.problem
                && problem.is_about_the_proxy()
                && !self.is_straight()
            {
                return Look::Broken(CutReason::Proxy { hop, problem });
            }
            if report.ip().is_some_and(|ip| self.recognizes(ip)) {
                return Look::Same(self.lasting());
            }
        }
        self.look_closely().await
    }

    /// Whether it has been let in already. Then it is the one the way shows from now on.
    fn recognizes(&self, ip: IpAddr) -> bool {
        let is_known = lock(&self.known).places.contains_key(&ip);
        if is_known {
            self.shows(ip);
        }
        is_known
    }

    /// The address, if it is the one the next connection shows too.
    fn lasting(&self) -> Option<IpAddr> {
        let known = lock(&self.known);
        known.last.filter(|_| !known.is_changing)
    }

    /// Whether it is only the next address of a way that shows one after another. Asked of nobody:
    /// it happens all the time, and nothing may break off for it.
    async fn goes_on_changing(&self, ip: IpAddr) -> bool {
        if !lock(&self.known).is_changing {
            return false;
        }
        let places = &self.sessions.inner.parts.places;
        let Ok(Some(place)) = places.find(ip).await else {
            return false;
        };
        self.lets_in(ip, &place, REMEMBERED_MS).await == Ok(())
    }

    /// Whether the way may show this address, which nobody knows yet: a proxy that changes its
    /// address stays in its country. From then on it is known.
    async fn lets_in(&self, ip: IpAddr, place: &Place, own_ms: i64) -> Result<(), CutReason> {
        // Only a program beside the profile can let it out past its server.
        let may_be_bare = self.is_near && !self.is_straight() && !self.is_tor;
        let own = if may_be_bare {
            self.own_address(own_ms).await
        } else {
            None
        };
        if own == Some(ip) {
            return Err(CutReason::Bare);
        }
        // The server of a VPN, or of a program such as Happ, may be in the country of the person.
        // When nobody knows their own address, only the network tells them apart.
        let has_twin = self.is_straight() || self.is_near && own.is_none();
        if !self.is_tor && !is_same_place(self.seen, place, has_twin) {
            let place = place.clone();
            return Err(CutReason::Moved { place });
        }
        lock(&self.known).places.insert(ip, Some(place.clone()));
        Ok(())
    }

    /// The way shows this address from now on, which has been let in. The person may want to know,
    /// unless they have a proxy that shows another one with every connection.
    fn shows(&self, ip: IpAddr) {
        let [was, now] = {
            let mut known = lock(&self.known);
            let last = known.last.replace(ip);
            let is_told = !known.is_changing && !self.is_tor && !self.is_straight();
            let Some(last) = last.filter(|last| is_told && *last != ip) else {
                return;
            };
            [last, ip].map(|ip| Address {
                ip,
                place: known.places.get(&ip).cloned().flatten(),
            })
        };
        // Back at the one of the start there is nothing to tell any more.
        let new = (self.seen.ip != Some(ip)).then(|| {
            let zone = |place: &Option<Place>| place.as_ref()?.time_zone.clone();
            NewAddress {
                since: self.sessions.inner.parts.clock.now_ms(),
                route_id: self.entrance.record.route_id,
                fits: zone(&now.place) == zone(&self.seen.place) && !self.seen.is_told,
                was,
                now,
            }
        });
        tracing::info!(profile = %self.id, "a profile shows another address");
        self.note(|entry| &mut entry.new_address, new);
    }

    /// Asks several services for the address and where it is.
    async fn look_closely(&self) -> Look {
        let parts = &self.sessions.inner.parts;
        let looked = parts
            .checks
            .look(self.entrance, Instant::now(), self.is_tor)
            .await;
        let shown = match looked {
            Ok(report) => gate::places_of(&report, &parts.places).await,
            Err(problem) => Err(problem),
        };
        let shown = match shown {
            Ok(shown) => shown,
            Err(LaunchProblem::Proxy { hop, reason }) => {
                let problem = reason;
                return Look::Broken(CutReason::Proxy { hop, problem });
            }
            // It takes every connection, and none leads anywhere.
            Err(_) => match self.entrance.trouble() {
                Some(HopProblem { hop, problem }) if problem == NetProblem::ServerSilent => {
                    return Look::Broken(CutReason::Proxy { hop, problem });
                }
                _ => return Look::Unknown,
            },
        };
        lock(&self.known).is_changing |= shown.len() > 1;
        for (ip, place) in &shown {
            if !self.recognizes(*ip) {
                if let Err(why) = self.lets_in(*ip, place, 0).await {
                    return Look::Broken(why);
                }
                self.shows(*ip);
            }
        }
        Look::Same(self.lasting())
    }

    /// `None` when nobody knows, or when the program itself may not go online without a proxy.
    async fn own_address(&self, not_older_than_ms: i64) -> Option<IpAddr> {
        let parts = &self.sessions.inner.parts;
        if parts.settings.view().await.db.network_app_route.is_some() {
            return None;
        }
        parts.checks.own_address(not_older_than_ms).await
    }

    /// Nothing goes out until the way is as it was. Whoever goes on another way closes this
    /// browser first.
    async fn cut(&self, mut why: CutReason) {
        self.entrance.shut().await;
        tracing::warn!(profile = %self.id, why = why.name(), "the way of a profile has broken off");
        let parts = &self.sessions.inner.parts;
        let since = parts.clock.now_ms();
        let mut pauses = RETRIES.into_iter().chain(std::iter::repeat(RETRIES[3]));
        let mut around = None;
        let approved = loop {
            let cut = Cut {
                since,
                route_id: self.entrance.record.route_id,
                why: why.clone(),
            };
            self.note(|entry| &mut entry.cut, Some(cut));
            sleep(pauses.next().unwrap_or(BREATH)).await;
            // A VPN comes back beside the address the computer has had without it, or its program
            // listens elsewhere. Nothing goes out now, so the straight way begins anew from there.
            let now = (way_out(), parts.network.system_proxy());
            if self.is_straight() && now.0.is_some() && around.as_ref() != Some(&now) {
                self.entrance.begin_anew().await;
                around = Some(now);
            }
            match self.look().await {
                Look::Same(ip) => break ip,
                Look::Broken(now) => why = now,
                Look::Unknown | Look::Offline => {}
            }
        };
        tracing::info!(profile = %self.id, "the way of a profile is back");
        self.entrance.open_again(approved).await;
        self.note(|entry| &mut entry.cut, None);
    }

    /// Writes down, for the window and for agents, how the way of the open browser is.
    fn note<T: PartialEq>(&self, what: impl Fn(&mut Entry) -> &mut T, value: T) {
        {
            let mut entries = self.sessions.entries();
            let Some(entry) = entries.get_mut(&self.id) else {
                return;
            };
            let is_running = matches!(entry.state, SessionState::Running { .. });
            let what = what(entry);
            if *what == value || !is_running {
                return;
            }
            *what = value;
        }
        self.sessions.tell();
    }
}

/// Whether it may still be the way of the start. `has_twin`: the address of the person may be in the
/// same country, so the time zone and the network count too.
fn is_same_place(seen: &Seen, now: &Place, has_twin: bool) -> bool {
    let Some(place) = &seen.place else {
        return false;
    };
    let is_twin = || (&place.time_zone, &place.network) == (&now.time_zone, &now.network);
    place.country == now.country && (!has_twin || is_twin())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(country: &str, network: &str) -> Place {
        serde_json::from_value(serde_json::json!({
            "country": country,
            "time_zone": "Europe/Berlin",
            "network": network,
        }))
        .unwrap()
    }

    #[test]
    fn another_country_is_another_place() {
        let seen = Seen {
            ip: Some([198, 51, 100, 20].into()),
            place: Some(place("DE", "One")),
            ..Seen::default()
        };
        // A proxy that changes its address stays in its country.
        assert!(is_same_place(&seen, &place("DE", "Two"), false));
        assert!(!is_same_place(&seen, &place("NL", "One"), false));
        // Without one another network means that the VPN is gone.
        assert!(is_same_place(&seen, &place("DE", "One"), true));
        assert!(!is_same_place(&seen, &place("DE", "Two"), true));
    }

    #[test]
    fn what_nobody_knew_at_the_start_is_not_taken_for_the_same() {
        assert!(!is_same_place(&Seen::default(), &place("DE", "One"), true));
    }
}
