//! Before a browser starts (04 §8): what sites will see of the way must agree with what the
//! fingerprint tells them.

use std::net::IpAddr;

use hp_domain::identity::{Geo, Identity};
use hp_domain::profile::ProfileCard;
use hp_domain::route::{CheckReport, Exit, Place};
use hp_domain::session::{Difference, GeoQuestion, LaunchProblem, OnMismatch};
use hp_fingerprint::{fitted, languages, question};

use crate::places::{NoBase, Places};

/// What to do with the fingerprint before the start.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Agrees,
    /// Give the profile these languages and this time zone.
    Fit(Geo),
    /// The person knows, and is not to be asked about this place again.
    Accept(Box<Accepted>),
}

/// A place whose difference from the fingerprint the person has accepted.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Accepted {
    pub country: String,
    pub time_zone: String,
}

/// The place all addresses of the exit are in.
pub async fn place_of(report: &CheckReport, places: &Places) -> Result<Place, LaunchProblem> {
    let mut found = places_of(report, places).await?.into_iter();
    let (_, first) = found.next().ok_or(LaunchProblem::ExitUnknown)?;
    let is_same = |(_, place): (IpAddr, Place)| {
        (&first.country, &first.time_zone) == (&place.country, &place.time_zone)
    };
    if found.all(is_same) {
        Ok(first)
    } else {
        Err(LaunchProblem::ExitChanging)
    }
}

/// The addresses of the exit, each with its place.
pub async fn places_of(
    report: &CheckReport,
    places: &Places,
) -> Result<Vec<(IpAddr, Place)>, LaunchProblem> {
    let ips = match &report.exit {
        Exit::Known { ip } => match &report.place {
            Some(place) if place.time_zone.is_some() => return Ok(vec![(*ip, place.clone())]),
            _ => std::slice::from_ref(ip),
        },
        Exit::Changing { ips } => ips,
        Exit::Unknown { .. } => {
            let proxy = report.problem.filter(|p| p.problem.is_about_the_proxy());
            return Err(proxy.map_or(LaunchProblem::ExitUnknown, LaunchProblem::from));
        }
    };
    let mut found = Vec::with_capacity(ips.len());
    for ip in ips {
        found.push((*ip, find(*ip, places).await?));
    }
    Ok(found)
}

async fn find(ip: IpAddr, places: &Places) -> Result<Place, LaunchProblem> {
    let found = match places.find(ip).await {
        // The first profile may be opened while the base is still on its way.
        Err(NoBase) if places.wait().await => places.find(ip).await,
        found => found,
    };
    match found {
        Err(NoBase) => Err(LaunchProblem::NoGeoBase),
        Ok(Some(place)) if place.time_zone.is_some() => Ok(place),
        Ok(_) => Err(LaunchProblem::PlaceUnknown { ip }),
    }
}

/// Compares a profile with the place it goes online from: that of its proxy, or that of this
/// computer with its own VPN if there is one.
pub fn judge(
    card: &ProfileCard,
    identity: &Identity,
    place: &Place,
    accepted: Option<&Accepted>,
    wish: OnMismatch,
) -> Result<Verdict, LaunchProblem> {
    let Some(asked) = question(identity.geo.as_ref(), place) else {
        return Ok(Verdict::Agrees);
    };
    decide(
        card,
        identity,
        asked,
        fitted(identity, place),
        accepted,
        wish,
    )
}

/// The same for a profile without a proxy when the place is not known: Windows tells the time
/// zone.
pub fn judge_by_clock(
    card: &ProfileCard,
    identity: &Identity,
    here: Option<(String, String)>,
    accepted: Option<&Accepted>,
    wish: OnMismatch,
) -> Result<Verdict, LaunchProblem> {
    let Some((language, time_zone)) = here else {
        return Ok(Verdict::Agrees);
    };
    let own = identity.geo.as_ref().map(|geo| geo.time_zone.clone());
    if own.as_ref() == Some(&time_zone) {
        return Ok(Verdict::Agrees);
    }
    let asked = GeoQuestion {
        place: None,
        time_zone: Some(Difference {
            own,
            wanted: time_zone.clone(),
        }),
        language: None,
    };
    let fitted = Geo {
        languages: languages(&language, &identity.seed),
        time_zone,
        geolocation: identity.geo.as_ref().map_or_default(|geo| geo.geolocation),
    };
    decide(card, identity, asked, Some(fitted), accepted, wish)
}

fn decide(
    card: &ProfileCard,
    identity: &Identity,
    asked: GeoQuestion,
    fitted: Option<Geo>,
    accepted: Option<&Accepted>,
    wish: OnMismatch,
) -> Result<Verdict, LaunchProblem> {
    let here = Accepted {
        country: asked
            .place
            .as_ref()
            .map_or_else(String::new, |place| place.country.clone()),
        time_zone: fitted
            .as_ref()
            .map_or_else(String::new, |geo| geo.time_zone.clone()),
    };
    // Sites have not seen a new profile yet, so it has nothing to lose.
    let is_new = card.last_launch_at.is_none() || card.has_new_fingerprint_each_time();
    match (wish, fitted) {
        (OnMismatch::AsIs, _) => Ok(Verdict::Accept(Box::new(here))),
        (OnMismatch::Fit, Some(geo)) => Ok(Verdict::Fit(geo)),
        (OnMismatch::Ask, _) if accepted == Some(&here) => Ok(Verdict::Agrees),
        (OnMismatch::Ask, Some(geo)) if is_new && !identity.has_own_place => Ok(Verdict::Fit(geo)),
        _ => Err(LaunchProblem::Geo(Box::new(asked))),
    }
}
