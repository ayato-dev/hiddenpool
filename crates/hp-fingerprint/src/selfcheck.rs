//! Whether sites see what the fingerprint says (04 §11).

use std::net::IpAddr;

use hp_domain::identity::{
    Aspect, Finding, Geolocation, Identity, Machine, OsFamily, Outcome, WebRtc,
};
use serde_json::Value;

use crate::place::current_name;

const PROBE: &str = include_str!("probe.js");

/// The script for a page. `stun` is the server that tells the address of datagrams.
#[must_use]
pub fn probe(stun: &str) -> String {
    PROBE.replace("STUN", stun)
}

/// Compares what a page has found out with the identity. `browser` is the version of the
/// browser, `exit` the address sites see.
#[must_use]
pub fn compare(
    identity: &Identity,
    browser: &str,
    exit: Option<IpAddr>,
    seen: &Value,
) -> Vec<Finding> {
    let page = &seen["page"];
    let major = browser.split('.').next().unwrap_or(browser);
    let (cores, memory, name) = match identity.machine {
        Machine::Camoucat { cores, .. } => (Some(cores), None, "Firefox"),
        Machine::AliasMode { cores, memory } => (cores, memory, "Chrome"),
    };
    let mut findings = Vec::new();
    let mut note = |aspect, outcome| findings.push(Finding { aspect, outcome });

    let agent = page["agent"].as_str().unwrap_or_default();
    let browser = format!("{name}/{major}.");
    note(
        Aspect::Browser,
        told(agent.contains(&browser), &browser, agent),
    );
    if identity.os.family == OsFamily::Windows {
        let platform = page["platform"].as_str().unwrap_or_default();
        let is_windows = platform == "Win32" && agent.contains("Windows NT 10.0");
        note(Aspect::System, told(is_windows, "Win32", platform));
    }
    for (aspect, wanted, key) in [
        (Aspect::Cores, cores, "cores"),
        (Aspect::Memory, memory, "memory"),
    ] {
        if let Some(wanted) = wanted {
            let is_so = page[key].as_f64() == Some(f64::from(wanted));
            note(
                aspect,
                told(is_so, &wanted.to_string(), &page[key].to_string()),
            );
        }
    }
    if let Some(screen) = identity.screen {
        let shown = (seen["screen"][0].as_u64(), seen["screen"][1].as_u64());
        let is_so = shown == (Some(screen.width.into()), Some(screen.height.into()));
        let wanted = format!("{} × {}", screen.width, screen.height);
        let shown = format!("{} × {}", seen["screen"][0], seen["screen"][1]);
        note(Aspect::Screen, told(is_so, &wanted, &shown));
    }
    if let Some(geo) = &identity.geo {
        let list = |value: &Value| {
            let tags = value.as_array().into_iter().flatten();
            tags.filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (wanted, shown) = (geo.languages.join(", "), list(&page["languages"]));
        note(Aspect::Language, told(wanted == shown, &wanted, &shown));
        let shown = page["zone"].as_str().unwrap_or_default();
        let is_so = current_name(shown) == current_name(&geo.time_zone);
        note(Aspect::TimeZone, told(is_so, &geo.time_zone, shown));
        let wanted = match geo.geolocation {
            Geolocation::Blocked => "denied",
            Geolocation::Exit => "prompt",
        };
        let shown = seen["location"].as_str();
        note(
            Aspect::Location,
            shown.map_or(Outcome::Unknown, |shown| {
                told(shown == wanted, wanted, shown)
            }),
        );
    }
    for (aspect, key) in [(Aspect::Frame, "frame"), (Aspect::Worker, "worker")] {
        note(aspect, same(page, &seen[key]));
    }
    note(Aspect::Calls, calls(identity.webrtc, exit, &seen["calls"]));
    let driven = seen["driven"].as_bool().unwrap_or(true);
    note(Aspect::Driven, told(!driven, "false", &driven.to_string()));
    findings
}

fn told(is_so: bool, expected: &str, actual: &str) -> Outcome {
    if is_so {
        return Outcome::Fine;
    }
    Outcome::Wrong {
        expected: expected.to_owned(),
        actual: actual.chars().take(200).collect(),
    }
}

/// Another part of the page has to tell the same as the page itself.
fn same(page: &Value, other: &Value) -> Outcome {
    if other["agent"].is_null() {
        return Outcome::Unknown;
    }
    let differs = page
        .as_object()
        .into_iter()
        .flatten()
        .find(|(key, value)| other[key.as_str()] != **value);
    match differs {
        None => Outcome::Fine,
        Some((key, value)) => Outcome::Wrong {
            expected: format!("{key}: {value}"),
            actual: format!("{key}: {}", other[key.as_str()]),
        },
    }
}

/// A call may show the address of the exit, a made-up name, or nothing.
fn calls(mode: WebRtc, exit: Option<IpAddr>, seen: &Value) -> Outcome {
    if mode == WebRtc::Off {
        return told(seen.is_null(), "-", &seen.to_string());
    }
    let Some(found) = seen.as_array() else {
        return Outcome::Unknown;
    };
    let addresses = found.iter().filter_map(Value::as_str).flat_map(|line| {
        // `candidate:1 1 udp 123 198.51.100.1 5000 typ srflx raddr 0.0.0.0 rport 0`
        let mut words = line.split(' ');
        let first = words.nth(4);
        first
            .into_iter()
            .chain(words.skip_while(|word| *word != "raddr").nth(1))
    });
    let foreign = addresses.filter_map(|word| word.parse::<IpAddr>().ok());
    let mut foreign = foreign.filter(|ip| !ip.is_unspecified() && Some(*ip) != exit);
    match foreign.next() {
        None => Outcome::Fine,
        Some(ip) => Outcome::Wrong {
            expected: exit.map_or_else(|| "-".to_owned(), |exit| exit.to_string()),
            actual: ip.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use hp_domain::identity::{Computer, IdentitySeed, Os};
    use hp_domain::profile::EngineId;
    use serde_json::json;

    use super::*;

    fn identity() -> Identity {
        let computer = Computer {
            os: Os {
                family: OsFamily::Windows,
                version: "11".into(),
            },
            cores: 8,
            memory_gb: None,
            monitor: None,
            fonts: [].into(),
            language: Some("de-DE".into()),
            time_zone: Some("Europe/Kiev".into()),
        };
        let seed = IdentitySeed::from_bytes([1; 16]);
        crate::generate(&EngineId::CAMOUCAT, &computer, seed, 0)
    }

    fn seen(identity: &Identity) -> Value {
        let Machine::Camoucat { cores, .. } = identity.machine else {
            return Value::Null;
        };
        let geo = identity.geo.as_ref().unwrap();
        let page = json!({ "agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:159.0) Firefox/159.0",
            "platform": "Win32", "cores": cores, "memory": null, "languages": geo.languages,
            "zone": "Europe/Kyiv", "offset": -120 });
        json!({ "page": page, "frame": page, "worker": page, "screen": [1920, 1080],
            "driven": false, "location": "denied", "calls": [
                "candidate:0 1 UDP 2122252543 4e2033db.local 49937 typ host",
                "candidate:1 1 UDP 1686052863 198.51.100.1 80 typ srflx raddr 0.0.0.0 rport 0" ] })
    }

    fn wrong(identity: &Identity, seen: &Value) -> Vec<Aspect> {
        let exit = Some([198, 51, 100, 1].into());
        let findings = compare(identity, "159.0", exit, seen);
        let wrong = findings.into_iter();
        wrong
            .filter(|found| found.outcome != Outcome::Fine)
            .map(|found| found.aspect)
            .collect()
    }

    #[test]
    fn a_browser_that_keeps_its_word_is_fine() {
        let identity = identity();
        assert_eq!(wrong(&identity, &seen(&identity)), []);
    }

    #[test]
    fn every_broken_word_is_found() {
        let identity = identity();
        let break_ = |path: &str, value: Value| {
            let mut seen = seen(&identity);
            *seen.pointer_mut(path).unwrap() = value;
            wrong(&identity, &seen)
        };
        assert_eq!(
            break_("/worker/zone", json!("Asia/Tokyo")),
            [Aspect::Worker]
        );
        assert_eq!(
            break_("/worker", json!({ "error": "silent" })),
            [Aspect::Worker]
        );
        assert_eq!(break_("/driven", json!(true)), [Aspect::Driven]);
        assert_eq!(break_("/location", json!("granted")), [Aspect::Location]);
        let home = json!(["candidate:1 1 UDP 1 192.168.1.5 80 typ host"]);
        assert_eq!(break_("/calls", home), [Aspect::Calls]);
        let behind =
            json!(["candidate:1 1 UDP 1 198.51.100.1 80 typ srflx raddr 10.0.0.7 rport 0"]);
        assert_eq!(break_("/calls", behind), [Aspect::Calls]);
        // The frame differs from the page together with it.
        let agent = json!("Mozilla/5.0 (Windows NT 10.0) Firefox/158.0");
        let broken = break_("/page/agent", agent);
        assert_eq!(broken, [Aspect::Browser, Aspect::Frame, Aspect::Worker]);
    }
}
