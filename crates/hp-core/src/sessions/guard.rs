//! Looks after the way of every open profile. When its proxy breaks off, or lets everything
//! through past its server, nothing goes out of the profile any more: until the way is as it
//! was, or until the person says how to go on.

use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use hp_domain::ProfileId;
use hp_domain::RouteId;
use hp_domain::route::{HopProblem, Place, Way};
use hp_domain::session::{Cut, CutReason, LaunchProblem, SessionState};
use hp_platform::net::way_out;
use serde::{Deserialize, Serialize};
use tokio::time::sleep;

use super::{SessionsService, gate};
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
    /// The address of this computer in its own network. A VPN that breaks off takes it along.
    #[serde(default)]
    pub own: Option<IpAddr>,
    /// The way begins with a program of this computer or of the home network, or with a VPN of
    /// the computer.
    #[serde(default = "nobody_knows")]
    pub is_near: bool,
}

/// An earlier version has not written it down, and it is better to look too often.
fn nobody_knows() -> bool {
    true
}

/// Where the profile leads out now.
#[derive(Debug, PartialEq, Eq)]
enum Look {
    Same,
    Broken(CutReason),
    /// The services that tell it do not answer.
    Unknown,
}

/// The way of one open profile.
struct Guard<'a> {
    sessions: &'a SessionsService,
    id: ProfileId,
    entrance: &'a Entrance,
    seen: &'a Seen,
    is_tor: bool,
    is_near: bool,
    /// Addresses the way may show: the one of the start, and others of the same place.
    known: Mutex<HashSet<IpAddr>>,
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
            known: Mutex::new(seen.ip.into_iter().collect()),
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
                    self.entrance.open_again().await;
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
                Look::Same => {
                    self.entrance.open_again().await;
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
                    if riddles >= RIDDLES && is_shut && way_out().is_some() {
                        self.cut(CutReason::Unclear).await;
                        (is_unsure, riddles) = (false, 0);
                    }
                }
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
            // Tor changes its address by itself all the time, but never to ours.
            let is_other = match ip {
                Some(ip) if self.is_tor => self.own_address().await == Some(ip),
                Some(ip) => !self.knows(ip),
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
        if way_out().is_none() {
            return Look::Unknown;
        }
        self.look().await
    }

    async fn look(&self) -> Look {
        let parts = &self.sessions.inner.parts;
        // Most of the time one short question is enough.
        if let Ok(report) = parts.checks.glance(self.entrance).await {
            if let Some(HopProblem { hop, problem }) = report.problem
                && problem.is_about_the_proxy()
                && !self.is_straight()
            {
                return Look::Broken(CutReason::Proxy { hop, problem });
            }
            if report.ip().is_some_and(|ip| self.knows(ip)) {
                return Look::Same;
            }
        }
        self.look_closely().await
    }

    fn knows(&self, ip: IpAddr) -> bool {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.contains(&ip)
    }

    /// Asks several services for the address and where it is.
    async fn look_closely(&self) -> Look {
        let parts = &self.sessions.inner.parts;
        let since = parts.clock.now_ms();
        let report = parts.checks.look(self.entrance, since, self.is_tor).await;
        let (ip, place) = match report {
            Ok(report) => (report.ip(), gate::place_of(&report, &parts.places).await),
            Err(problem) => (None, Err(problem)),
        };
        match place {
            Err(LaunchProblem::Proxy { hop, reason }) => Look::Broken(CutReason::Proxy {
                hop,
                problem: reason,
            }),
            // One address after another, and in different places at that.
            Err(LaunchProblem::ExitChanging) => Look::Broken(CutReason::Moved { place: None }),
            Err(_) => Look::Unknown,
            Ok(place) => {
                // The address is the one it was.
                let ip = ip.filter(|ip| !self.knows(*ip));
                let Some(ip) = ip else { return Look::Same };
                let own = if self.is_straight() {
                    None
                } else {
                    self.own_address().await
                };
                if own == Some(ip) {
                    return Look::Broken(CutReason::Bare);
                }
                // The server of a VPN, or of a program such as Happ, may be in the country of the
                // person. When nobody knows their own address, only the network tells them apart.
                let has_twin = self.is_straight() || self.is_near && own.is_none();
                if self.is_tor || is_same_place(self.seen, &place, has_twin) {
                    let known = self.known.lock();
                    known.unwrap_or_else(PoisonError::into_inner).insert(ip);
                    Look::Same
                } else {
                    Look::Broken(CutReason::Moved { place: Some(place) })
                }
            }
        }
    }

    /// `None` when nobody knows, or when the program itself may not go online without a proxy.
    async fn own_address(&self) -> Option<IpAddr> {
        let parts = &self.sessions.inner.parts;
        if parts.settings.view().await.db.network_app_route.is_some() {
            return None;
        }
        parts.checks.own_address().await
    }

    /// Nothing goes out until the way is as it was. Whoever goes on another way closes this
    /// browser first.
    async fn cut(&self, mut why: CutReason) {
        self.entrance.shut().await;
        tracing::warn!(profile = %self.id, why = why.name(), "the way of a profile has broken off");
        let since = self.sessions.inner.parts.clock.now_ms();
        let pauses = RETRIES.iter().chain(std::iter::repeat(&RETRIES[3]));
        for pause in pauses {
            self.tell(Some(Cut {
                since,
                route_id: self.entrance.record.route_id,
                why: why.clone(),
            }));
            sleep(*pause).await;
            self.begins_anew().await;
            match self.look().await {
                Look::Same => break,
                Look::Broken(now) => why = now,
                Look::Unknown => {}
            }
        }
        tracing::info!(profile = %self.id, "the way of a profile is back");
        self.entrance.open_again().await;
        self.tell(None);
    }

    fn tell(&self, cut: Option<Cut>) {
        {
            let mut entries = self.sessions.entries();
            let Some(entry) = entries.get_mut(&self.id) else {
                return;
            };
            if entry.cut == cut || !matches!(entry.state, SessionState::Running { .. }) {
                return;
            }
            entry.cut = cut;
        }
        self.sessions.tell();
    }
}

/// Whether sites would take it for the same place. `has_twin`: the address of the person may be in
/// the same place, so the network counts too.
fn is_same_place(seen: &Seen, now: &Place, has_twin: bool) -> bool {
    let Some(place) = &seen.place else {
        return false;
    };
    let is_there = (&place.country, &place.time_zone) == (&now.country, &now.time_zone);
    is_there && (!has_twin || place.network == now.network)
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
            own: None,
            is_near: false,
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
