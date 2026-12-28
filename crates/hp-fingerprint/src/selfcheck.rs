//! Whether sites see what the fingerprint says (04 §11).

use std::net::IpAddr;

use hp_domain::identity::{
    Aspect, Device, DeviceKind, Finding, Geolocation, Identity, Machine, Monitor, OsFamily,
    Outcome, ScreenSize, WebRtc, user_agent,
};
use hp_domain::profile::EngineId;
use serde_json::Value;

use crate::edit::names_another;
use crate::place::is_same_zone;

const PROBE: &str = include_str!("probe.js");

/// The script for a page. `stun` is the server that tells the address of datagrams.
#[must_use]
pub fn probe(stun: &str) -> String {
    PROBE.replace("STUN", stun)
}

/// What an identity is checked in.
#[derive(Debug, Clone, Default)]
pub struct Stand {
    /// The version of the browser.
    pub browser: String,
    /// The address sites see.
    pub exit: Option<IpAddr>,
    /// Whether anybody knows where that is.
    pub has_place: bool,
    /// The real one.
    pub monitor: Option<Monitor>,
}

/// Compares what a page has found out with the identity.
#[must_use]
pub fn compare(identity: &Identity, stand: &Stand, seen: &Value) -> Vec<Finding> {
    let page = &seen["page"];
    let (cores, memory) = match identity.machine {
        Machine::Camoucat { cores, .. } => (Some(cores), None),
        Machine::AliasMode { cores, memory, .. } => (cores, memory),
    };
    // Safari does not tell it.
    let memory = memory.filter(|_| identity.kind() != DeviceKind::Iphone);
    let mut findings = Vec::new();
    let mut note = |aspect, outcome| findings.push(Finding { aspect, outcome });

    let agent = page["agent"].as_str().unwrap_or_default();
    let own = identity.user_agent.as_deref();
    let own = own.filter(|own| !names_another(own, identity));
    let wanted = user_agent(own, &identity.os, &identity.engine(), &stand.browser);
    note(Aspect::Browser, told(agent == wanted, &wanted, agent));
    let platform = page["platform"].as_str().unwrap_or_default();
    let wanted = identity.os.family.platform();
    let system = if platform == wanted {
        version(identity, seen["version"].as_str())
    } else {
        told(false, wanted, platform)
    };
    note(Aspect::System, system);
    let gpu = match &identity.device {
        // Its pages are told the words of Safari, whatever the browser needs on this system.
        Some(device) if device.kind == DeviceKind::Iphone => Some(device.gpu.clone()),
        _ => identity.gpu(OsFamily::HERE),
    };
    if let Some(gpu) = gpu {
        let wanted = gpu.renderer.as_str();
        let shown = seen["gpu"].as_str();
        note(
            Aspect::Gpu,
            shown.map_or(Outcome::Unknown, |shown| {
                told(shown == wanted, wanted, shown)
            }),
        );
    }
    if identity.kind().is_phone() {
        let touch = &seen["touch"];
        // Fingers, an upright window no wider than the screen, and nothing only a computer has.
        let width = identity.screen.map_or(0, |screen| screen.width);
        let fits = touch["width"]
            .as_u64()
            .is_some_and(|wide| wide <= width.into());
        let has_fingers = touch["points"] == 5 && touch["events"] == true;
        let is_phone = has_fingers && touch["upright"] == true && touch["desk"] == false && fits;
        let wanted = format!("5, {width}");
        note(Aspect::Touch, told(is_phone, &wanted, &touch.to_string()));
    } else if identity.device.is_some() {
        // The screen here may answer to them.
        let touch = &seen["touch"];
        let has_none = touch["points"] == 0 && touch["events"] == false;
        note(Aspect::Touch, told(has_none, "0", &touch.to_string()));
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
    let monitor = stand.monitor.map(Monitor::css_size);
    // This computer shows whatever monitor the window stands on.
    let is_told = identity.device.is_some() || identity.is_drawn() || identity.screen != monitor;
    if let Some(size) = identity.screen.filter(|_| is_told) {
        for (aspect, outcome) in screen(identity, size, seen) {
            note(aspect, outcome);
        }
    }
    for (aspect, outcome) in scale(identity, stand.monitor, seen) {
        note(aspect, outcome);
    }
    if !seen["battery"].is_null() {
        note(Aspect::Battery, battery(identity, &seen["battery"]));
    }
    if let Some(geo) = &identity.geo {
        let list = |value: &Value| {
            let tags = value.as_array().into_iter().flatten();
            tags.filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (wanted, shown) = (geo.languages.join(", "), list(&page["languages"]));
        let language = if wanted == shown {
            language(&wanted, page["locale"].as_str().unwrap_or_default())
        } else {
            told(false, &wanted, &shown)
        };
        note(Aspect::Language, language);
        let shown = page["zone"].as_str().unwrap_or_default();
        let is_so = is_same_zone(shown, &geo.time_zone);
        note(Aspect::TimeZone, told(is_so, &geo.time_zone, shown));
        let wanted = match identity.geolocation(OsFamily::HERE) {
            Geolocation::Blocked => "denied",
            // There is nothing to tell, and the browser would tell the real one.
            Geolocation::Exit if !stand.has_place => "denied",
            Geolocation::Exit | Geolocation::At(_) => "prompt",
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
    note(
        Aspect::Calls,
        calls(identity.webrtc, stand.exit, &seen["calls"]),
    );
    let driven = seen["driven"].as_bool().unwrap_or(true);
    note(Aspect::Driven, told(!driven, "false", &driven.to_string()));
    findings
}

/// Whether the version the browser tells, if it does, is that of the system. The number Windows gives
/// itself inside is 13 or more since Windows 11.
fn version(identity: &Identity, shown: Option<&str>) -> Outcome {
    let wanted = identity.os.version.as_str();
    let Some(shown) = shown.filter(|_| !wanted.is_empty()) else {
        return Outcome::Fine;
    };
    let is_so = match identity.os.family {
        OsFamily::Windows => {
            let inside = shown
                .split('.')
                .next()
                .and_then(|inside| inside.parse::<u16>().ok());
            inside.is_some_and(|inside| (inside >= 13) == (wanted != "10"))
        }
        // This computer tells its own, and it may be newer than the profile.
        OsFamily::Macos if identity.device.is_none() => true,
        _ => shown.starts_with(wanted),
    };
    told(is_so, wanted, shown)
}

/// Whether the browser itself writes in the first of the languages it `tells`.
fn language(tells: &str, writes: &str) -> Outcome {
    let ends = ['-', ','];
    let is_so = tells.split(ends).next() == writes.split(ends).next();
    told(is_so, tells, writes)
}

/// Its size, and that every device with Windows or macOS has bars that take something of it. Those of
/// this computer are where the person has put them.
fn screen(identity: &Identity, size: ScreenSize, seen: &Value) -> Vec<(Aspect, Outcome)> {
    let shown = &seen["screen"];
    let is_so = shown[0] == size.width && shown[1] == size.height;
    let wanted = format!("{} × {}", size.width, size.height);
    let shown = format!("{} × {}", shown[0], shown[1]);
    let mut found = vec![(Aspect::Screen, told(is_so, &wanted, &shown))];
    let has_bars = matches!(identity.os.family, OsFamily::Windows | OsFamily::Macos);
    if has_bars && identity.device.is_some() {
        let free = &seen["free"];
        let is_less = free.as_u64().is_some_and(|free| free < size.height.into());
        let wanted = format!("< {}", size.height);
        found.push((Aspect::Available, told(is_less, &wanted, &free.to_string())));
    }
    found
}

/// The scale of the page and that of its headers, where the browser is told one: of this computer it
/// shows the real one.
fn scale(identity: &Identity, monitor: Option<Monitor>, seen: &Value) -> Vec<(Aspect, Outcome)> {
    let real = monitor.filter(|_| identity.is_drawn());
    let real = real.map(|monitor| f64::from(monitor.scale_percent));
    let device = identity.device.as_ref();
    let own = device.map(|device| f64::from(device.density) / 100.);
    let own = own.filter(|_| identity.engine() == EngineId::ALIASMODE);
    let Some(wanted) = own.or(real) else {
        return Vec::new();
    };
    let compared = |shown: Option<f64>| {
        let is_so = shown.is_some_and(|shown| (shown - wanted).abs() < 0.01);
        let shown = shown.map_or_else(|| "-".to_owned(), percent);
        told(is_so, &percent(wanted), &shown)
    };
    let asked = seen["asked"]["sec-ch-dpr"].as_str();
    let asked = asked.and_then(|asked| asked.parse::<f64>().ok());
    let asked = asked.map(|asked| asked * 100.);
    let headers = if identity.kind() == DeviceKind::Iphone {
        // Safari does not know such headers.
        told(asked.is_none(), "-", &asked.map_or_default(percent))
    } else {
        compared(asked)
    };
    let page = seen["density"].as_f64().map(|shown| shown * 100.);
    vec![
        (Aspect::Density, compared(page)),
        (Aspect::Headers, headers),
    ]
}

/// A computer without a battery tells of a full one.
fn battery(identity: &Identity, level: &Value) -> Outcome {
    let charge = identity.device.as_ref().and_then(|device| device.battery);
    let wanted = format!("{} %", charge.unwrap_or(Device::FULL));
    level.as_f64().map_or(Outcome::Unknown, |level| {
        let shown = percent(level * 100.);
        told(shown == wanted, &wanted, &shown)
    })
}

fn percent(number: f64) -> String {
    format!("{} %", (number * 100.).round() / 100.)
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
    use hp_domain::identity::{Computer, Device, IdentitySeed, Os};
    use hp_domain::profile::EngineId;
    use serde_json::json;

    use super::*;

    fn identity() -> Identity {
        identity_of(DeviceKind::This)
    }

    fn identity_of(kind: DeviceKind) -> Identity {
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
        crate::generate(&EngineId::CAMOUCAT, kind, &computer, seed, 0)
    }

    fn seen(identity: &Identity) -> Value {
        let Machine::Camoucat { cores, .. } = identity.machine else {
            return Value::Null;
        };
        let geo = identity.geo.as_ref().unwrap();
        let page = json!({ "agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:159.0) \
                Gecko/20100101 Firefox/159.0",
            "platform": "Win32", "cores": cores, "memory": null, "languages": geo.languages,
            "zone": "Europe/Kyiv", "locale": "de", "offset": -120 });
        json!({ "page": page, "frame": page, "worker": page, "screen": [1920, 1080],
            "free": 1032, "density": 1, "version": null, "battery": null, "asked": null,
            "driven": false, "location": "prompt", "calls": [
                "candidate:0 1 UDP 2122252543 4e2033db.local 49937 typ host",
                "candidate:1 1 UDP 1686052863 198.51.100.1 80 typ srflx raddr 0.0.0.0 rport 0" ] })
    }

    fn stand() -> Stand {
        Stand {
            browser: "159.0".to_owned(),
            exit: Some([198, 51, 100, 1].into()),
            has_place: true,
            monitor: None,
        }
    }

    fn wrong(identity: &Identity, seen: &Value) -> Vec<Aspect> {
        let findings = compare(identity, &stand(), seen);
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
        // It has no interface in German and writes its dates in English.
        let broken = break_("/page/locale", json!("en-US"));
        assert_eq!(broken, [Aspect::Language, Aspect::Frame, Aspect::Worker]);
        assert_eq!(break_("/location", json!("granted")), [Aspect::Location]);
        // Nobody knows where the exit is, so sites have to be refused.
        let nowhere = Stand {
            has_place: false,
            ..stand()
        };
        let location = |seen: &Value| {
            let mut found = compare(&identity, &nowhere, seen).into_iter();
            found
                .find(|found| found.aspect == Aspect::Location)
                .unwrap()
        };
        let mut refused = seen(&identity);
        assert_ne!(location(&refused).outcome, Outcome::Fine);
        refused["location"] = json!("denied");
        assert_eq!(location(&refused).outcome, Outcome::Fine);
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

    /// What Chrome tells beyond Firefox. A site puts it side by side.
    #[test]
    fn a_browser_that_contradicts_itself_is_found() {
        let device = |kind| {
            let mut identity = identity_of(kind);
            identity.machine = Machine::ALIASMODE;
            "11".clone_into(&mut identity.os.version);
            if let Some(device) = &mut identity.device {
                (device.density, device.battery) = (12_500, Some(40));
            }
            identity
        };
        let wrong = |identity: &Identity, monitor: Option<Monitor>, seen: Value| -> Vec<Aspect> {
            let stand = Stand { monitor, ..stand() };
            let findings = compare(identity, &stand, &seen).into_iter();
            let own = [
                Aspect::System,
                Aspect::Density,
                Aspect::Headers,
                Aspect::Battery,
            ];
            let wrong = findings.filter(|found| found.outcome != Outcome::Fine);
            let wrong = wrong.map(|found| found.aspect);
            wrong.filter(|aspect| own.contains(aspect)).collect()
        };
        let told = |version: &str, density: f64, header: &str, charge: u8| {
            json!({ "page": { "platform": "Win32" }, "version": version, "density": density,
                "asked": { "sec-ch-dpr": header }, "battery": f64::from(charge) / 100. })
        };
        let windows = device(DeviceKind::Windows);
        let good = told("19.0.0", 1.25, "1.25", 40);
        assert_eq!(wrong(&windows, None, good), []);
        let bad = told("10.0.0", 1.25, "1", 87);
        let all = [Aspect::System, Aspect::Headers, Aspect::Battery];
        assert_eq!(wrong(&windows, None, bad), all);
        let bad = told("19.0.0", 1.5, "1.25", 40);
        assert_eq!(wrong(&windows, None, bad), [Aspect::Density]);

        // This computer shows its own scale, except where the engine has drawn one.
        let real = Monitor {
            width: 2880,
            height: 1620,
            scale_percent: 150,
        };
        let mut this = device(DeviceKind::This);
        assert!(this.is_drawn());
        let drawn = told("19.0.0", 1.25, "1.5", 100);
        assert_eq!(wrong(&this, Some(real), drawn.clone()), [Aspect::Density]);
        this.machine = Machine::AliasMode {
            cores: None,
            memory: None,
            fonts: vec!["Arial".to_owned()],
        };
        assert_eq!(wrong(&this, Some(real), drawn), []);
        let frozen = told("10.0.0", 1.5, "1.5", 62);
        let both = [Aspect::System, Aspect::Battery];
        assert_eq!(wrong(&this, Some(real), frozen), both);
    }

    #[test]
    fn a_device_has_bars_and_this_computer_the_monitor_its_window_is_on() {
        let size = |width, height| ScreenSize { width, height };
        let wrong = |identity: &Identity, monitor: Option<Monitor>, free: u32| {
            let stand = Stand { monitor, ..stand() };
            let seen = json!({ "screen": [1920, 1080], "free": free });
            let found = compare(identity, &stand, &seen).into_iter();
            let found = found.filter(|found| found.outcome != Outcome::Fine);
            let own = [Aspect::Screen, Aspect::Available];
            let found = found.map(|found| found.aspect);
            found
                .filter(|aspect| own.contains(aspect))
                .collect::<Vec<_>>()
        };
        let mut windows = identity_of(DeviceKind::Windows);
        windows.screen = Some(size(1920, 1080));
        assert_eq!(wrong(&windows, None, 1032), []);
        assert_eq!(wrong(&windows, None, 1080), [Aspect::Available]);
        windows.screen = Some(size(1536, 864));
        assert_eq!(wrong(&windows, None, 816), [Aspect::Screen]);

        // Its check may open on the second one, and the bars may hide.
        let mut this = identity();
        this.screen = Some(size(2560, 1440));
        let own = Monitor {
            width: 2560,
            height: 1440,
            scale_percent: 100,
        };
        assert_eq!(wrong(&this, Some(own), 1080), []);
        this.screen = Some(size(1536, 864));
        assert_eq!(wrong(&this, Some(own), 1080), [Aspect::Screen]);
    }

    #[test]
    fn another_device_has_to_be_seen_as_it_is() {
        let mut identity = identity_of(DeviceKind::Linux);
        let device = identity.device.clone().unwrap();
        let mut seen = seen(&identity);
        let agent = "Mozilla/5.0 (X11; Linux x86_64; rv:159.0) Gecko/20100101 Firefox/159.0";
        for part in ["page", "frame", "worker"] {
            seen[part]["agent"] = json!(agent);
            seen[part]["platform"] = json!("Linux x86_64");
        }
        let screen = identity.screen.unwrap();
        seen["screen"] = json!([screen.width, screen.height]);
        seen["gpu"] = json!(device.gpu.renderer);
        seen["touch"] = json!({ "points": 0, "events": false });
        assert_eq!(wrong(&identity, &seen), []);
        seen["gpu"] = json!("ANGLE (NVIDIA, the card of this computer)");
        assert_eq!(wrong(&identity, &seen), [Aspect::Gpu]);
        // A screen that answers to fingers is that of this computer.
        seen["gpu"] = json!(device.gpu.renderer);
        seen["touch"] = json!({ "points": 10, "events": true });
        assert_eq!(wrong(&identity, &seen), [Aspect::Touch]);
        // A phone is more than its name.
        identity.device = Some(Device {
            kind: DeviceKind::Android,
            ..device.clone()
        });
        seen["touch"] = json!({ "points": 0, "events": false, "width": 500 });
        assert_eq!(wrong(&identity, &seen), [Aspect::Touch]);
        seen["touch"] = json!({ "points": 5, "events": true, "width": screen.width,
            "upright": true, "desk": false });
        assert_eq!(wrong(&identity, &seen), []);
        seen["touch"]["desk"] = json!(true);
        assert_eq!(wrong(&identity, &seen), [Aspect::Touch]);
        seen["touch"]["desk"] = json!(false);
        // The words of the person are of another phone than the headers beside them.
        let (named, usual) = (identity.clone(), seen.clone());
        let words = "Mozilla/5.0 (Linux; Android 9; SM-G960F) Gecko/20100101 Firefox/159.0";
        identity.user_agent = Some(words.to_owned());
        for corner in ["page", "frame", "worker"] {
            seen[corner]["agent"] = json!(words);
        }
        assert_eq!(wrong(&identity, &seen), [Aspect::Browser]);
        (identity, seen) = (named, usual);
        // Whatever the browser needs to be told here, pages of an iPhone hear what Safari says.
        let own = identity.device.as_mut().unwrap();
        own.kind = DeviceKind::Iphone;
        own.gpu.renderer = "Apple GPU".to_owned();
        identity.machine = Machine::ALIASMODE;
        let gpu = |seen: &Value| {
            let found = compare(&identity, &stand(), seen).into_iter();
            let mut found = found.filter(|found| found.aspect == Aspect::Gpu);
            found.next().unwrap().outcome
        };
        seen["gpu"] = json!("Apple GPU");
        assert_eq!(gpu(&seen), Outcome::Fine);
        seen["gpu"] = json!("ANGLE (Apple Inc., Apple GPU, OpenGL ES 3.2)");
        assert_ne!(gpu(&seen), Outcome::Fine);
    }
}
