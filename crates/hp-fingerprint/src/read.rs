//! Reads a fingerprint that a person has brought: our own, the JSON of another program, or only
//! a User-Agent. Other programs name the same things a little differently, so names are compared
//! by their ends and without points and lines: `navigator.userAgent`, `navigator:user_agent`.

use hp_domain::identity::{
    Computer, Device, DeviceKind, DeviceParts, EditField, Geolocation, Gpu, Identity, IdentityEdit,
    ReadProblem, ScreenSize, phone_of_agent, user_agent, without_phone,
};
use hp_domain::profile::EngineId;
use hp_domain::route::Point;
use serde_json::Value;

use crate::edit::edited;
use crate::offer::limits;
use crate::{Draw, devices};

/// Nobody has a fingerprint longer than this.
const LONGEST: usize = 1 << 20;

/// What the text of another program tells, before anybody has asked whether it fits.
#[derive(Default)]
struct Told {
    agent: Option<String>,
    model: Option<String>,
    gpu_vendor: Option<String>,
    gpu_renderer: Option<String>,
    cores: Option<u16>,
    memory: Option<u16>,
    width: Option<u32>,
    height: Option<u32>,
    density: Option<u16>,
    battery: Option<u8>,
    cameras: Option<u8>,
    microphones: Option<u8>,
    language: Option<String>,
    region: Option<String>,
    time_zone: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
}

/// The change that makes the identity what the text tells, as far as this browser and this
/// computer can show it, and what had to be left out.
pub fn read(
    text: &str,
    identity: &Identity,
    computer: &Computer,
) -> Result<(IdentityEdit, Vec<EditField>), ReadProblem> {
    let text = text.trim();
    if text.is_empty() || text.len() > LONGEST {
        return Err(ReadProblem::Nothing);
    }
    let of_agent = |agent: &str| DeviceParts {
        user_agent: Some(agent.to_owned()),
        ..DeviceParts::default()
    };
    let mut wish: IdentityEdit = match serde_json::from_str::<Value>(text) {
        // Some programs keep a fingerprint as a text inside of another.
        Ok(Value::String(inner)) => match serde_json::from_str(&inner) {
            Ok(value) => wish_of(&value),
            Err(_) => of_agent(&inner).into(),
        },
        Ok(value) => wish_of(&value),
        Err(_) if text.starts_with("Mozilla/") => of_agent(text).into(),
        Err(_) => return Err(ReadProblem::Nothing),
    };
    if is_nothing(&wish) {
        return Err(ReadProblem::Nothing);
    }
    let parts = &mut wish.parts;
    if let (None, Some(agent)) = (parts.device, &parts.user_agent) {
        parts.device = Some(kind_of(agent)?);
    }
    let agent = parts.user_agent.as_deref();
    if let Some((version, model)) = agent.and_then(phone_of_agent) {
        parts.system.get_or_insert_with(|| version.to_owned());
        if !model.is_empty() {
            parts.model.get_or_insert_with(|| model.to_owned());
        }
    }
    if parts.device == Some(DeviceKind::Iphone) && !DeviceKind::Iphone.fits(&identity.engine()) {
        return Err(ReadProblem::Iphone);
    }
    Ok(fit(wish, identity, computer))
}

/// The identity with the device of a preset, as far as this computer can show it.
#[must_use]
pub fn taken_over(parts: &DeviceParts, identity: &Identity, computer: &Computer) -> Identity {
    let (edit, _) = fit(parts.clone().into(), identity, computer);
    // Every step on the way has fitted already.
    edited(identity, &edit, computer).unwrap_or_else(|_| identity.clone())
}

/// Whether nobody could tell what device or place it is about.
fn is_nothing(wish: &IdentityEdit) -> bool {
    let parts = &wish.parts;
    parts.device.is_none()
        && parts.user_agent.is_none()
        && parts.gpu.is_none()
        && parts.cores.is_none()
        && parts.screen.is_none()
        && wish.time_zone.is_none()
        && wish.language.is_none()
}

fn wish_of(value: &Value) -> IdentityEdit {
    let own = value.get("identity").unwrap_or(value);
    if let Ok(identity) = serde_json::from_value::<Identity>(own.clone()) {
        return wish_of_our_own(identity);
    }
    let mut told = Told::default();
    told.hear("", value);
    told.wish()
}

/// Everything but the seed: with that the two profiles would be twins.
fn wish_of_our_own(identity: Identity) -> IdentityEdit {
    let mut parts = identity.parts();
    // What the browser decides by itself is nothing to bring along.
    parts.cores = parts.cores.filter(|cores| *cores != 0);
    parts.memory = parts.memory.filter(|memory| *memory != 0);
    let mut wish = IdentityEdit {
        webrtc: Some(identity.webrtc),
        ..parts.into()
    };
    // Where it goes online from belongs to its proxy, unless the person has chosen it.
    if let Some(geo) = identity.geo {
        wish.geolocation = Some(geo.geolocation);
        if identity.has_own_place {
            wish.language = geo.languages.into_iter().next();
            wish.time_zone = Some(geo.time_zone);
        }
    }
    wish
}

fn kind_of(agent: &str) -> Result<DeviceKind, ReadProblem> {
    let has = |word: &str| agent.contains(word);
    let kinds = [
        ("iPhone", DeviceKind::Iphone),
        ("Android", DeviceKind::Android),
        ("Windows", DeviceKind::Windows),
        ("Mac", DeviceKind::Mac),
        ("Linux", DeviceKind::Linux),
    ];
    let kind = kinds.into_iter().find(|(word, _)| has(word));
    kind.map(|(_, kind)| kind).ok_or(ReadProblem::Nothing)
}

/// Tries one thing after the other, each on top of what has fitted already.
struct Trial<'a> {
    identity: &'a Identity,
    computer: &'a Computer,
    edit: IdentityEdit,
    left_out: Vec<EditField>,
}

impl Trial<'_> {
    fn put(&mut self, field: EditField, change: impl FnOnce(&mut IdentityEdit)) -> bool {
        let mut wider = self.edit.clone();
        change(&mut wider);
        let fits = edited(self.identity, &wider, self.computer).is_ok();
        if fits {
            self.edit = wider;
        } else {
            self.left_out.push(field);
        }
        fits
    }

    /// The identity as it would be now.
    fn so_far(&self) -> Identity {
        let changed = edited(self.identity, &self.edit, self.computer);
        changed.unwrap_or_else(|_| self.identity.clone())
    }
}

fn fit(
    wish: IdentityEdit,
    identity: &Identity,
    computer: &Computer,
) -> (IdentityEdit, Vec<EditField>) {
    let engine = identity.engine();
    let is_chrome = engine == EngineId::ALIASMODE;
    let mut trial = Trial {
        identity,
        computer,
        edit: IdentityEdit::default(),
        left_out: Vec::new(),
    };
    let parts = wish.parts;
    let is_that_kind = parts
        .device
        .is_none_or(|kind| trial.put(EditField::Device, |edit| edit.parts.device = Some(kind)));
    let kind = trial.so_far().kind();
    let gpu = parts.gpu.as_ref();
    let gpu = gpu.and_then(|gpu| devices::fitting_gpu(gpu, kind, &engine, computer));
    let is_ours = |model: &String| {
        kind == DeviceKind::Android || devices::known(kind, model, computer).is_some()
    };
    let model = parts.model.filter(is_ours);
    let is_known = model
        .is_some_and(|model| trial.put(EditField::Model, |edit| edit.parts.model = Some(model)));
    // Until now it is a phone that chance has given, with a card and a screen of its own.
    if kind.is_phone() && !is_known {
        let mut draw = Draw::new(&identity.seed, "phone");
        let (screen, density) = (parts.screen, parts.density);
        let model = devices::phone_with(kind, gpu.as_ref(), screen, density, computer, &mut draw);
        trial.put(EditField::Model, |edit| edit.parts.model = model);
    }
    match gpu {
        Some(gpu) => {
            trial.put(EditField::Gpu, |edit| edit.parts.gpu = Some(gpu));
        }
        None if parts.gpu.is_some() => trial.left_out.push(EditField::Gpu),
        None => {}
    }
    // The 10 of an Android is not that of a Windows.
    let system = parts
        .system
        .filter(|system| is_that_kind && !system.is_empty());
    if let Some(system) = system {
        trial.put(EditField::System, |edit| edit.parts.system = Some(system));
    }
    if let Some(agent) = parts.user_agent {
        // The usual words need not be kept: they grow older with the browser by themselves.
        let os = trial.so_far().os;
        let usual = user_agent(None, &os, &engine, "0");
        let is_usual = user_agent(Some(&without_phone(&agent)), &os, &engine, "0") == usual;
        let agent = if is_usual { String::new() } else { agent };
        trial.put(EditField::UserAgent, |edit| {
            edit.parts.user_agent = Some(agent);
        });
    }
    let limits = limits(&trial.so_far(), computer);
    // A computer cannot do more than it has; the nearest it can do is better than nothing.
    let nearest = |wanted: u16, offered: &[u16]| {
        let below = offered.iter().rev().find(|offered| **offered <= wanted);
        // Nothing means that the browser decides.
        let nearest = below.or(offered.first()).filter(|_| wanted != 0);
        nearest.copied().unwrap_or(wanted)
    };
    if let Some(cores) = parts.cores {
        let cores = nearest(cores, &limits.cores);
        trial.put(EditField::Cores, |edit| edit.parts.cores = Some(cores));
    }
    if let Some(memory) = parts.memory.filter(|_| is_chrome) {
        let memory = nearest(memory, &limits.memory);
        trial.put(EditField::Memory, |edit| edit.parts.memory = Some(memory));
    }
    if let Some(screen) = parts.screen {
        trial.put(EditField::Screen, |edit| edit.parts.screen = Some(screen));
    }
    if let Some(density) = parts.density {
        trial.put(EditField::Density, |edit| {
            edit.parts.density = Some(density);
        });
    }
    if let Some(battery) = parts.battery {
        trial.put(EditField::Battery, |edit| {
            edit.parts.battery = Some(battery);
        });
    }
    if let Some(cameras) = parts.cameras {
        trial.put(EditField::Cameras, |edit| {
            edit.parts.cameras = Some(cameras);
        });
    }
    if let Some(count) = parts.microphones {
        trial.put(EditField::Microphones, |edit| {
            edit.parts.microphones = Some(count);
        });
    }
    trial.edit.parts.noise = parts.noise.filter(|_| is_chrome);
    if let Some(language) = wish.language {
        trial.put(EditField::Language, |edit| edit.language = Some(language));
    }
    if let Some(zone) = wish.time_zone {
        trial.put(EditField::TimeZone, |edit| edit.time_zone = Some(zone));
    }
    if let Some(answer) = wish.geolocation {
        trial.put(EditField::Geolocation, |edit| {
            edit.geolocation = Some(answer);
        });
    }
    if let Some(webrtc) = wish.webrtc {
        trial.put(EditField::WebRtc, |edit| edit.webrtc = Some(webrtc));
    }
    (trial.edit, trial.left_out)
}

impl Told {
    fn wish(self) -> IdentityEdit {
        let vendor = self.gpu_vendor.unwrap_or_default();
        let agent = self.agent.as_deref();
        let is_phone = agent.is_some_and(|agent| kind_of(agent).is_ok_and(DeviceKind::is_phone));
        // Most computers that tell of a full battery have none: pages see the same.
        let has_none = |charge: u8| charge == Device::FULL && !is_phone;
        let charge = |charge| if has_none(charge) { 0 } else { charge };
        let point = self.latitude.zip(self.longitude);
        let point = point
            .map(|(latitude, longitude)| Geolocation::At(Point::from_degrees(latitude, longitude)));
        let parts = DeviceParts {
            model: self.model,
            gpu: self.gpu_renderer.map(|renderer| Gpu { vendor, renderer }),
            cores: self.cores,
            memory: self.memory,
            screen: self
                .width
                .zip(self.height)
                .map(|(width, height)| ScreenSize { width, height }),
            density: self.density,
            battery: self.battery.map(charge),
            cameras: self.cameras,
            microphones: self.microphones,
            user_agent: self.agent,
            ..DeviceParts::default()
        };
        IdentityEdit {
            language: self.language.map(|language| match self.region {
                Some(region) if !language.contains('-') => format!("{language}-{region}"),
                _ => language,
            }),
            time_zone: self.time_zone,
            geolocation: point,
            ..parts.into()
        }
    }

    fn hear(&mut self, path: &str, value: &Value) {
        match value {
            Value::Object(fields) => {
                for (name, value) in fields {
                    let name = name.chars().filter(char::is_ascii_alphanumeric);
                    let name: String = name.map(|c| c.to_ascii_lowercase()).collect();
                    self.hear(&format!("{path}{name}"), value);
                }
            }
            Value::Array(items) if path.ends_with("languages") => {
                if let Some(first) = items.first().and_then(Value::as_str) {
                    self.language.get_or_insert_with(|| first.to_owned());
                }
            }
            Value::String(text) => self.hear_text(path, text.trim()),
            Value::Number(number) => {
                if let Some(number) = number.as_f64() {
                    self.hear_number(path, number);
                }
            }
            _ => {}
        }
    }

    fn hear_text(&mut self, path: &str, text: &str) {
        if text.is_empty() {
            return;
        }
        // A fingerprint may be kept as a text inside of a profile.
        if text.starts_with('{') {
            if let Ok(inner) = serde_json::from_str(text) {
                self.hear(path, &inner);
            }
            return;
        }
        if let Ok(number) = text.parse() {
            self.hear_number(path, number);
            return;
        }
        let ends = |names: &[&str]| names.iter().any(|name| path.ends_with(name));
        let place = if ends(&["useragent"]) {
            &mut self.agent
        } else if ends(&["renderer"]) {
            &mut self.gpu_renderer
        } else if ends(&["glvendor", "cardvendor", "gpuvendor", "unmaskedvendor"]) {
            &mut self.gpu_vendor
        } else if ends(&["timezone", "timezoneid"]) {
            &mut self.time_zone
        } else if ends(&["navigatorlanguage", "localelanguage", "locale"]) {
            &mut self.language
        } else if ends(&["localeregion"]) {
            &mut self.region
        } else if ends(&["model"]) {
            &mut self.model
        } else {
            return;
        };
        place.get_or_insert_with(|| text.to_owned());
    }

    fn hear_number(&mut self, path: &str, number: f64) {
        if !number.is_finite() {
            return;
        }
        let ends = |names: &[&str]| names.iter().any(|name| path.ends_with(name));
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a number that does not fit becomes the largest, which nothing accepts"
        )]
        let whole = number.round() as u32;
        let small = u16::try_from(whole).unwrap_or(u16::MAX);
        let count = u8::try_from(whole).unwrap_or(u8::MAX);
        if ends(&["screenwidth"]) {
            self.width.get_or_insert(whole);
        } else if ends(&["screenheight"]) {
            self.height.get_or_insert(whole);
        } else if ends(&["hardwareconcurrency", "logicalcores"]) {
            self.cores.get_or_insert(small);
        } else if ends(&["devicememory"]) {
            self.memory.get_or_insert(small);
        } else if ends(&["pixelratio"]) {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "as above"
            )]
            let density = (number * 10_000.).round() as u16;
            self.density.get_or_insert(density);
        } else if ends(&["batterylevel"]) {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "as above"
            )]
            let charge = (number * 100.).round() as u8;
            self.battery.get_or_insert(charge.max(1));
        } else if ends(&["webcams", "videoinputcount"]) {
            self.cameras.get_or_insert(count);
        } else if ends(&["micros", "audioinputcount"]) {
            self.microphones.get_or_insert(count);
        } else if ends(&["latitude"]) {
            self.latitude.get_or_insert(number);
        } else if ends(&["longitude"]) {
            self.longitude.get_or_insert(number);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use hp_domain::identity::{IdentitySeed, Machine, Monitor, Os, OsFamily, WebRtc};
    use serde_json::json;

    use super::*;

    fn computer() -> Computer {
        Computer {
            os: Os {
                family: OsFamily::Windows,
                version: "11".into(),
            },
            cores: 12,
            memory_gb: Some(16),
            monitor: Some(Monitor {
                width: 1920,
                height: 1080,
                scale_percent: 100,
            }),
            fonts: BTreeSet::new(),
            language: Some("en-US".into()),
            time_zone: Some("Europe/London".into()),
        }
    }

    fn profile(engine: &EngineId, kind: DeviceKind, seed: u8) -> Identity {
        let seed = IdentitySeed::from_bytes([seed; 16]);
        crate::generate(engine, kind, &computer(), seed, 0)
    }

    fn after(text: &str, engine: &EngineId) -> (Identity, Vec<EditField>) {
        let own = profile(engine, DeviceKind::This, 1);
        let (edit, left_out) = read(text, &own, &computer()).unwrap();
        (edited(&own, &edit, &computer()).unwrap(), left_out)
    }

    #[test]
    fn a_user_agent_alone_tells_the_device() {
        let phone = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
                     Chrome/150.0.0.0 Mobile Safari/537.36";
        let (identity, left_out) = after(phone, &EngineId::ALIASMODE);
        assert_eq!(identity.kind(), DeviceKind::Android);
        // These are the usual words.
        assert_eq!((identity.user_agent, left_out), (None, Vec::new()));
        // Words of old name the phone, and a Chrome of today does not say them any more.
        let old = "Mozilla/5.0 (Linux; Android 14; SM-S911B) AppleWebKit/537.36 (KHTML, like Gecko) \
                   Chrome/112.0.5615.135 Mobile Safari/537.36";
        let (identity, left_out) = after(old, &EngineId::ALIASMODE);
        assert_eq!((identity.user_agent, left_out), (None, Vec::new()));
        assert_eq!(identity.os.version, "14");
        assert_eq!(identity.device.unwrap().model, "SM-S911B");
        let (identity, left_out) = after(&old.replace("SM-S911B", "X-1"), &EngineId::ALIASMODE);
        assert_eq!(
            (identity.user_agent, left_out),
            (None, vec![EditField::Model])
        );
        let (identity, left_out) = after(phone, &EngineId::CAMOUCAT);
        assert_eq!(identity.kind(), DeviceKind::This);
        assert!(left_out.contains(&EditField::Device), "{left_out:?}");
        // Firefox cannot be a phone, and Android 10 is no Windows 10.
        let own = profile(&EngineId::CAMOUCAT, DeviceKind::Windows, 1);
        let mut newer = own.clone();
        newer.os.version = "11".into();
        let (edit, left_out) = read(&old.replace("14", "10"), &newer, &computer()).unwrap();
        assert_eq!(edited(&newer, &edit, &computer()).unwrap(), newer);
        assert_eq!(left_out, [EditField::Device, EditField::UserAgent]);
    }

    #[test]
    fn a_phone_is_found_by_its_card() {
        let told = |renderer: &str, more: serde_json::Value| {
            let mut text = json!({
                "userAgent": "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like \
                    Gecko) Chrome/150.0.0.0 Mobile Safari/537.36",
                "webgl": { "vendor": "Google Inc. (Qualcomm)", "renderer": renderer },
            });
            let more = more.as_object().unwrap().clone();
            text.as_object_mut().unwrap().extend(more);
            text.to_string()
        };
        let adreno = "ANGLE (Qualcomm, Adreno (TM) 740, OpenGL ES 3.2)";
        let screen = json!({ "screen": { "width": 384, "height": 824 } });
        for seed in 0..20 {
            let own = profile(&EngineId::ALIASMODE, DeviceKind::This, seed);
            let after = |text: &str| {
                let (edit, left_out) = read(text, &own, &computer()).unwrap();
                let new = edited(&own, &edit, &computer()).unwrap();
                (new.device.unwrap(), left_out)
            };
            let (device, left_out) = after(&told(adreno, json!({})));
            assert_eq!(left_out, []);
            assert_eq!(
                (device.gpu.name(), &*device.gpu.vendor),
                ("Adreno (TM) 740", "Qualcomm")
            );
            let with_it = ["SM-S918B", "SM-S916B", "SM-S911B", "2211133G"];
            assert!(with_it.contains(&&*device.model), "{}", device.model);
            // Of those with this card, the one with this screen.
            let (device, left_out) = after(&told(adreno, screen.clone()));
            assert_eq!((&*device.model, left_out), ("SM-S918B", Vec::new()));

            // Nobody here knows a phone with this one, or this phone has another.
            let unknown = told(
                "ANGLE (Samsung Electronics Co., Ltd., Xclipse 940)",
                json!({}),
            );
            let other = told(adreno, json!({ "model": "Pixel 9" }));
            for text in [unknown, other] {
                let (device, left_out) = after(&text);
                assert_eq!(left_out, [EditField::Gpu]);
                let ready = devices::known(device.kind, &device.model, &computer()).unwrap();
                let card =
                    devices::ready_gpu(ready, device.kind, &EngineId::ALIASMODE, &computer());
                assert_eq!(card, Some(device.gpu));
            }
        }
    }

    #[test]
    fn a_phone_is_not_put_together_of_two() {
        let told = |screen: (u32, u32), ratio: f64, memory: u16| {
            json!({
                "userAgent": "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like \
                    Gecko) Chrome/150.0.0.0 Mobile Safari/537.36",
                "screen": { "width": screen.0, "height": screen.1 },
                "devicePixelRatio": ratio,
                "deviceMemory": memory,
            })
            .to_string()
        };
        let memory_of = |identity: &Identity| match identity.machine {
            Machine::AliasMode { memory, .. } => memory,
            Machine::Camoucat { .. } => None,
        };
        for seed in 0..20 {
            let own = profile(&EngineId::ALIASMODE, DeviceKind::This, seed);
            let after = |text: &str| {
                let (edit, left_out) = read(text, &own, &computer()).unwrap();
                (edited(&own, &edit, &computer()).unwrap(), left_out)
            };
            // No card is told, and the screen finds a phone that has it.
            let (identity, left_out) = after(&told((360, 800), 3., 8));
            let shown = identity.screen.unwrap();
            let device = identity.device.as_ref().unwrap();
            assert_eq!((shown.width, shown.height), (360, 800));
            assert_eq!((device.density, left_out), (30_000, Vec::new()));
            // Nobody here knows a phone like that: it stays one people have, and that is said.
            let (identity, left_out) = after(&told((400, 700), 2., 4));
            let device = identity.device.as_ref().unwrap();
            let phone = devices::known(device.kind, &device.model, &computer()).unwrap();
            assert_eq!(
                identity.screen,
                Some(phone.shown.size()),
                "{}",
                device.model
            );
            assert_eq!(device.density, phone.shown.density);
            assert!(phone.memory.contains(&memory_of(&identity).unwrap()));
            assert!(left_out.starts_with(&[EditField::Screen, EditField::Density]));
        }
    }

    #[test]
    fn a_full_battery_is_none_except_that_of_a_phone() {
        let told = |system: &str, level: f64| {
            let agent = format!("Mozilla/5.0 ({system}) Chrome/150.0.0.0 Safari/537.36");
            let battery = json!({ "charging": true, "level": level });
            json!({ "userAgent": agent, "battery": battery }).to_string()
        };
        let windows = "Windows NT 10.0; Win64; x64";
        for (system, level, wanted) in [
            (windows, 1., None),
            (windows, 0.4, Some(40)),
            ("Linux; Android 10; K", 1., Some(Device::FULL)),
        ] {
            let (identity, _) = after(&told(system, level), &EngineId::ALIASMODE);
            assert_eq!(identity.device.unwrap().battery, wanted, "{system}");
        }
    }

    #[test]
    fn the_usual_words_take_the_place_of_those_a_person_has_written() {
        let engine = EngineId::ALIASMODE;
        let mut own = profile(&engine, DeviceKind::Windows, 1);
        let old = "Mozilla/5.0 (Windows NT 10.0; WOW64) Chrome/140.0.0.0 Safari/537.36";
        own.user_agent = Some(old.to_owned());
        let source = profile(&engine, DeviceKind::Windows, 2);
        let usual = user_agent(None, &source.os, &engine, "150.0.7000.12");
        for text in [json!({ "identity": source }).to_string(), usual] {
            let (edit, left_out) = read(&text, &own, &computer()).unwrap();
            let new = edited(&own, &edit, &computer()).unwrap();
            assert_eq!((new.user_agent, left_out), (None, Vec::new()));
        }
    }

    #[test]
    fn an_iphone_is_only_for_chrome() {
        let phone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15";
        let own = profile(&EngineId::ALIASMODE, DeviceKind::This, 1);
        let (edit, _) = read(phone, &own, &computer()).unwrap();
        assert_eq!(edit.parts.device, Some(DeviceKind::Iphone));
        let fox = profile(&EngineId::CAMOUCAT, DeviceKind::This, 1);
        assert_eq!(
            read(phone, &fox, &computer()).unwrap_err(),
            ReadProblem::Iphone
        );
        let read = |text: &str| read(text, &own, &computer()).unwrap_err();
        assert_eq!(read("hello"), ReadProblem::Nothing);
        assert_eq!(read("{\"a\": 1}"), ReadProblem::Nothing);
    }

    #[test]
    fn the_names_of_other_programs_are_understood() {
        let flat = json!({
            "navigator.userAgent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36",
            "navigator.hardwareConcurrency": 64,
            "navigator.deviceMemory": 8,
            "screen.width": 1600, "screen.height": 900,
            "window.devicePixelRatio": 1.25,
            "webGl:vendor": "Google Inc. (AMD)",
            "webGl:renderer": "ANGLE (AMD, AMD Radeon RX 6600 (0x000073FF) Direct3D11 vs_5_0 \
                ps_5_0, D3D11)",
            "timezone": "Asia/Tokyo", "locale:language": "ja", "locale:region": "JP",
            "geolocation:latitude": 35.68, "geolocation:longitude": 139.69,
        });
        let nested = json!({ "fingerprint": {
            "navigator": {
                "userAgent": flat["navigator.userAgent"], "hardwareConcurrency": 64,
                "deviceMemory": "8", "languages": ["ja-JP", "ja"],
            },
            "screen": { "width": 1600, "height": 900, "devicePixelRatio": 1.25 },
            "videoCard": { "vendor": flat["webGl:vendor"], "renderer": flat["webGl:renderer"] },
            "timezone": { "id": "Asia/Tokyo" },
            "geolocation": { "latitude": 35.68, "longitude": 139.69 },
        }});
        for text in [
            flat.to_string(),
            nested.to_string(),
            json!(flat.to_string()).to_string(),
        ] {
            let (identity, left_out) = after(&text, &EngineId::ALIASMODE);
            assert_eq!(left_out, []);
            let device = identity.device.unwrap();
            assert_eq!(device.kind, DeviceKind::Windows);
            assert_eq!(device.gpu.name(), "AMD Radeon RX 6600");
            assert_eq!(device.density, 12_500);
            let size = identity.screen.unwrap();
            assert_eq!((size.width, size.height), (1600, 900));
            // This computer has only twelve.
            let hardware = match identity.machine {
                Machine::AliasMode { cores, memory, .. } => (cores, memory),
                Machine::Camoucat { .. } => (None, None),
            };
            assert_eq!(hardware, (Some(12), Some(8)));
            let geo = identity.geo.unwrap();
            assert_eq!(geo.languages, ["ja", "en-US", "en"]);
            assert_eq!(geo.time_zone, "Asia/Tokyo");
            let point = Point::from_degrees(35.68, 139.69);
            assert_eq!(geo.geolocation, Geolocation::At(point));
        }
    }

    #[test]
    fn our_own_comes_back_whole_but_not_as_a_twin() {
        for kind in DeviceKind::ALL {
            let mut source = profile(&EngineId::ALIASMODE, kind, 9);
            source.webrtc = WebRtc::Connections;
            let text = json!({ "identity": source }).to_string();
            let (copy, left_out) = after(&text, &EngineId::ALIASMODE);
            assert_eq!(left_out, [], "{kind:?}");
            assert_ne!(copy.seed, source.seed);
            assert_eq!(
                (
                    &copy.device,
                    &copy.machine,
                    copy.screen,
                    &copy.os,
                    copy.noise,
                    copy.webrtc
                ),
                (
                    &source.device,
                    &source.machine,
                    source.screen,
                    &source.os,
                    source.noise,
                    source.webrtc
                ),
            );
        }
    }

    #[test]
    fn a_card_is_told_in_the_words_of_the_browser() {
        let text = json!({
            "userAgent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:150.0) Gecko/20100101 \
                Firefox/150.0",
            "webgl": { "renderer": "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x2504) Direct3D11)" },
        });
        let (identity, left_out) = after(&text.to_string(), &EngineId::CAMOUCAT);
        assert_eq!(left_out, []);
        let gpu = identity.device.unwrap().gpu;
        assert_eq!(gpu.name(), "NVIDIA GeForce GTX 980");
    }
}
