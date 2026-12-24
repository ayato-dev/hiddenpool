//! Reads a fingerprint that a person has brought: our own, the JSON of another program, or only
//! a User-Agent. Other programs name the same things a little differently, so names are compared
//! by their ends and without points and lines: `navigator.userAgent`, `navigator:user_agent`.

use hp_domain::identity::{
    Computer, DeviceKind, EditField, Geolocation, Gpu, Identity, IdentityEdit, Machine,
    ReadProblem, ScreenSize, user_agent,
};
use hp_domain::profile::EngineId;
use hp_domain::route::Point;
use serde_json::Value;

use crate::devices;
use crate::edit::{choices, edited, engine_of};

/// Nobody has a fingerprint longer than this.
const LONGEST: usize = 1 << 20;

/// What the text tells, before anybody has asked whether it fits.
#[derive(Default)]
struct Told {
    kind: Option<DeviceKind>,
    system: Option<String>,
    noise: Option<bool>,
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
    geolocation: Option<Geolocation>,
    webrtc: Option<hp_domain::identity::WebRtc>,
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
    let mut told = Told::default();
    match serde_json::from_str::<Value>(text) {
        // Some programs keep a fingerprint as a text inside of another.
        Ok(Value::String(inner)) => match serde_json::from_str(&inner) {
            Ok(value) => told.hear_all(&value),
            Err(_) => told.agent = Some(inner),
        },
        Ok(value) => told.hear_all(&value),
        Err(_) if text.starts_with("Mozilla/") => told.agent = Some(text.to_owned()),
        Err(_) => return Err(ReadProblem::Nothing),
    }
    if told.is_empty() {
        return Err(ReadProblem::Nothing);
    }
    let kind = match (told.kind, &told.agent) {
        (Some(kind), _) => Some(kind),
        (None, Some(agent)) => Some(kind_of(agent)?),
        (None, None) => None,
    };
    if kind == Some(DeviceKind::Iphone) && !DeviceKind::Iphone.fits(&engine_of(identity)) {
        return Err(ReadProblem::Iphone);
    }
    Ok(fit(told, kind, identity, computer))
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
    told: Told,
    kind: Option<DeviceKind>,
    identity: &Identity,
    computer: &Computer,
) -> (IdentityEdit, Vec<EditField>) {
    let engine = engine_of(identity);
    let mut trial = Trial {
        identity,
        computer,
        edit: IdentityEdit::default(),
        left_out: Vec::new(),
    };
    if let Some(kind) = kind {
        trial.put(EditField::Device, |edit| edit.device = Some(kind));
    }
    let kind = trial.so_far().kind();
    let known = devices::models(kind, &engine, computer);
    let is_known = |model: &String| known.iter().any(|known| known.code == *model);
    let is_ours = |model: &String| kind == DeviceKind::Android || is_known(model);
    if let Some(model) = told.model.filter(is_ours) {
        trial.put(EditField::Model, |edit| edit.model = Some(model));
    }
    if let Some(system) = told.system.filter(|system| !system.is_empty()) {
        trial.put(EditField::System, |edit| edit.system = Some(system));
    }
    if let Some(agent) = told.agent {
        // The usual words need not be kept: they grow older with the browser by themselves.
        let os = trial.so_far().os;
        let usual = user_agent(None, &os, &engine, "0");
        let is_usual = user_agent(Some(&agent), &os, &engine, "0") == usual;
        if !is_usual {
            trial.put(EditField::UserAgent, |edit| edit.user_agent = Some(agent));
        }
    }
    if let Some(renderer) = told.gpu_renderer {
        let vendor = told.gpu_vendor.unwrap_or_default();
        let gpu = devices::fitting_gpu(&Gpu { vendor, renderer }, kind, &engine, computer);
        match gpu {
            Some(gpu) => {
                trial.put(EditField::Gpu, |edit| edit.gpu = Some(gpu));
            }
            None => trial.left_out.push(EditField::Gpu),
        }
    }
    let offered = choices(&trial.so_far(), computer);
    // A computer cannot do more than it has; the nearest it can do is better than nothing.
    let nearest = |wanted: u16, offered: &[u16]| {
        let below = offered.iter().rev().find(|offered| **offered <= wanted);
        below.or(offered.first()).copied().unwrap_or(wanted)
    };
    if let Some(cores) = told.cores {
        let cores = nearest(cores, &offered.cores);
        trial.put(EditField::Cores, |edit| edit.cores = Some(cores));
    }
    if let Some(memory) = told.memory.filter(|_| engine == EngineId::ALIASMODE) {
        let memory = nearest(memory, &offered.memory);
        trial.put(EditField::Memory, |edit| edit.memory = Some(memory));
    }
    if let (Some(width), Some(height)) = (told.width, told.height) {
        let screen = ScreenSize { width, height };
        trial.put(EditField::Screen, |edit| edit.screen = Some(screen));
    }
    if let Some(density) = told.density {
        trial.put(EditField::Density, |edit| edit.density = Some(density));
    }
    if let Some(battery) = told.battery {
        trial.put(EditField::Battery, |edit| edit.battery = Some(battery));
    }
    if let Some(cameras) = told.cameras {
        trial.put(EditField::Cameras, |edit| edit.cameras = Some(cameras));
    }
    if let Some(count) = told.microphones {
        trial.put(EditField::Microphones, |edit| {
            edit.microphones = Some(count);
        });
    }
    if let Some(noise) = told.noise.filter(|_| engine == EngineId::ALIASMODE) {
        trial.edit.noise = Some(noise);
    }
    fit_place(&mut trial, told.language, told.region, told.time_zone);
    let point = told.latitude.zip(told.longitude);
    let point = point
        .map(|(latitude, longitude)| Geolocation::At(Point::from_degrees(latitude, longitude)));
    if let Some(answer) = told.geolocation.or(point) {
        trial.put(EditField::Geolocation, |edit| {
            edit.geolocation = Some(answer);
        });
    }
    if let Some(webrtc) = told.webrtc {
        trial.put(EditField::WebRtc, |edit| edit.webrtc = Some(webrtc));
    }
    (trial.edit, trial.left_out)
}

fn fit_place(
    trial: &mut Trial<'_>,
    language: Option<String>,
    region: Option<String>,
    time_zone: Option<String>,
) {
    if let Some(language) = language {
        let whole = match region {
            Some(region) if !language.contains('-') => format!("{language}-{region}"),
            _ => language,
        };
        trial.put(EditField::Language, |edit| edit.language = Some(whole));
    }
    if let Some(zone) = time_zone {
        trial.put(EditField::TimeZone, |edit| edit.time_zone = Some(zone));
    }
}

impl Told {
    fn is_empty(&self) -> bool {
        self.kind.is_none()
            && self.agent.is_none()
            && self.gpu_renderer.is_none()
            && self.cores.is_none()
            && self.width.is_none()
            && self.time_zone.is_none()
            && self.language.is_none()
    }

    fn hear_all(&mut self, value: &Value) {
        let own = value.get("identity").unwrap_or(value);
        if let Ok(identity) = serde_json::from_value::<Identity>(own.clone()) {
            self.hear_our_own(identity);
        } else {
            self.hear("", value);
        }
    }

    /// Everything but the seed: with that the two profiles would be twins.
    fn hear_our_own(&mut self, identity: Identity) {
        self.kind = Some(identity.kind());
        self.noise = Some(identity.noise);
        self.agent = identity.user_agent;
        self.webrtc = Some(identity.webrtc);
        if let Some(screen) = identity.screen {
            (self.width, self.height) = (Some(screen.width), Some(screen.height));
        }
        match identity.machine {
            Machine::Camoucat { cores, .. } => self.cores = Some(cores),
            Machine::AliasMode { cores, memory, .. } => (self.cores, self.memory) = (cores, memory),
        }
        if let Some(device) = identity.device {
            self.system = Some(identity.os.version);
            self.model = Some(device.model).filter(|model| !model.is_empty());
            self.gpu_vendor = Some(device.gpu.vendor);
            self.gpu_renderer = Some(device.gpu.renderer);
            self.density = Some(device.density);
            self.battery = Some(device.battery.unwrap_or(0));
            self.cameras = Some(device.cameras);
            self.microphones = Some(device.microphones);
        }
        // Where it goes online from belongs to its proxy, unless the person has chosen it.
        if let Some(geo) = identity.geo {
            self.geolocation = Some(geo.geolocation);
            if identity.has_own_place {
                self.language = geo.languages.into_iter().next();
                self.time_zone = Some(geo.time_zone);
            }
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

    use hp_domain::identity::{IdentitySeed, Monitor, Os, OsFamily, WebRtc};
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
        let (identity, left_out) = after(phone, &EngineId::CAMOUCAT);
        assert_eq!(identity.kind(), DeviceKind::This);
        assert!(left_out.contains(&EditField::Device), "{left_out:?}");
    }

    #[test]
    fn an_iphone_is_only_for_chrome() {
        let phone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15";
        let own = profile(&EngineId::ALIASMODE, DeviceKind::This, 1);
        let (edit, _) = read(phone, &own, &computer()).unwrap();
        assert_eq!(edit.device, Some(DeviceKind::Iphone));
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
            assert_eq!(geo.languages[0], "ja-JP");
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
