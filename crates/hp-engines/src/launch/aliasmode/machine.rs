//! The whole machine for `AliasMode`: what a page, its workers and the headers tell of a device
//! that is not this computer. The engine takes from this computer whatever is missing here, so
//! everything that differs between devices has to be said.

use hp_domain::identity::{Device, DeviceKind, Gpu, Identity, Machine, OsFamily, user_agent};
use hp_domain::profile::EngineId;
use serde_json::{Map, Value, json};

use super::super::{Launch, TASK_BAR};

/// The menu bar of a Mac with a notch, in CSS pixels.
const MENU_BAR: u32 = 38;
/// The bar at the top of a desktop with Ubuntu.
const TOP_BAR: u32 = 32;
const GIBIBYTE: u64 = 1 << 30;

/// The voices every Chrome fetches from Google.
const GOOGLE_VOICES: [(&str, &str); 19] = [
    ("Google Deutsch", "de-DE"),
    ("Google US English", "en-US"),
    ("Google UK English Female", "en-GB"),
    ("Google UK English Male", "en-GB"),
    ("Google español", "es-ES"),
    ("Google español de Estados Unidos", "es-US"),
    ("Google français", "fr-FR"),
    ("Google हिन्दी", "hi-IN"),
    ("Google Bahasa Indonesia", "id-ID"),
    ("Google italiano", "it-IT"),
    ("Google 日本語", "ja-JP"),
    ("Google 한국의", "ko-KR"),
    ("Google Nederlands", "nl-NL"),
    ("Google polski", "pl-PL"),
    ("Google português do Brasil", "pt-BR"),
    ("Google русский", "ru-RU"),
    ("Google 普通话（中国大陆）", "zh-CN"),
    ("Google 粤語（香港）", "zh-HK"),
    ("Google 國語（臺灣）", "zh-TW"),
];
const WINDOWS_VOICES: [(&str, &str); 3] = [
    ("Microsoft David - English (United States)", "en-US"),
    ("Microsoft Mark - English (United States)", "en-US"),
    ("Microsoft Zira - English (United States)", "en-US"),
];
const MAC_VOICES: [(&str, &str); 14] = [
    ("Samantha", "en-US"),
    ("Alice", "it-IT"),
    ("Amélie", "fr-CA"),
    ("Anna", "de-DE"),
    ("Daniel", "en-GB"),
    ("Karen", "en-AU"),
    ("Kyoko", "ja-JP"),
    ("Luciana", "pt-BR"),
    ("Milena", "ru-RU"),
    ("Mónica", "es-ES"),
    ("Paulina", "es-MX"),
    ("Thomas", "fr-FR"),
    ("Tingting", "zh-CN"),
    ("Yuna", "ko-KR"),
];
const ANDROID_VOICES: [(&str, &str); 12] = [
    ("English United States", "en_US"),
    ("English United Kingdom", "en_GB"),
    ("French France", "fr_FR"),
    ("German Germany", "de_DE"),
    ("Hindi India", "hi_IN"),
    ("Indonesian Indonesia", "in_ID"),
    ("Italian Italy", "it_IT"),
    ("Japanese Japan", "ja_JP"),
    ("Korean South Korea", "ko_KR"),
    ("Portuguese Brazil", "pt_BR"),
    ("Russian Russia", "ru_RU"),
    ("Spanish Spain", "es_ES"),
];

/// What `WebGL` can do on a phone; the engine only takes away from what this computer can do.
const PHONE_EXTENSIONS: [&str; 24] = [
    "ANGLE_instanced_arrays",
    "EXT_blend_minmax",
    "EXT_color_buffer_half_float",
    "EXT_disjoint_timer_query",
    "EXT_float_blend",
    "EXT_sRGB",
    "EXT_texture_filter_anisotropic",
    "KHR_parallel_shader_compile",
    "OES_element_index_uint",
    "OES_fbo_render_mipmap",
    "OES_standard_derivatives",
    "OES_texture_float",
    "OES_texture_half_float",
    "OES_texture_half_float_linear",
    "OES_vertex_array_object",
    "WEBGL_color_buffer_float",
    "WEBGL_compressed_texture_astc",
    "WEBGL_compressed_texture_etc",
    "WEBGL_compressed_texture_etc1",
    "WEBGL_debug_renderer_info",
    "WEBGL_debug_shaders",
    "WEBGL_depth_texture",
    "WEBGL_lose_context",
    "WEBGL_multi_draw",
];

/// Whether the engine has to be told the whole machine instead of drawing it from the seed.
pub fn is_needed(identity: &Identity) -> bool {
    identity.device.is_some() || identity.user_agent.is_some()
}

pub fn describe(launch: &Launch<'_>) -> Value {
    let identity = launch.identity;
    let own = identity.user_agent.as_deref();
    let agent = user_agent(own, &identity.os, &EngineId::ALIASMODE, launch.version);
    let mut machine = Map::new();
    let mut tell = |key: &str, value: Value| {
        machine.insert(key.to_owned(), value);
    };
    // The noise follows from it.
    tell("id", json!(format!("hp-{}", identity.seed.to_hex())));
    tell("browser", json!({ "user_agent": agent }));
    if let Machine::AliasMode {
        cores,
        memory,
        fonts,
    } = &identity.machine
    {
        if let Some(cores) = cores {
            tell("cpu", json!({ "logical_cores": cores }));
        }
        if let Some(memory) = memory {
            let bytes = u64::from(*memory) * GIBIBYTE;
            tell("memory", json!({ "total_bytes": bytes }));
        }
        if !fonts.is_empty() {
            let generic = generic_fonts(identity.kind());
            tell(
                "fonts",
                json!({ "enumeration_allowlist": fonts, "generic_family_map": generic }),
            );
        }
    }
    if let Some(geo) = &identity.geo {
        let languages = geo.languages.join(",");
        tell(
            "locale",
            json!({ "accept_languages": languages, "timezone": geo.time_zone }),
        );
    }
    if let Some(screen) = screen(identity) {
        tell("screen", screen);
    }
    if let Some(device) = &identity.device {
        for (key, value) in of_device(device, identity) {
            tell(key, value);
        }
    }
    Value::Object(machine)
}

fn screen(identity: &Identity) -> Option<Value> {
    let size = identity.screen?;
    let (top, below) = match identity.kind() {
        DeviceKind::This | DeviceKind::Windows => (0, TASK_BAR),
        DeviceKind::Mac => (MENU_BAR, 0),
        DeviceKind::Linux => (TOP_BAR, 0),
        DeviceKind::Android => (0, 0),
    };
    let mut screen = json!({
        "width": size.width,
        "height": size.height,
        "avail_width": size.width,
        "avail_height": size.height.saturating_sub(top + below),
        "avail_left": 0,
        "avail_top": top,
    });
    if let Some(device) = &identity.device {
        let is_mac = device.kind == DeviceKind::Mac;
        screen["device_pixel_ratio"] = json!(f64::from(device.density) / 10_000.);
        screen["color_depth"] = json!(if is_mac { 30 } else { 24 });
        screen["color_gamut"] = json!(if is_mac { "p3" } else { "srgb" });
        screen["hdr"] = json!(false);
    }
    Some(screen)
}

fn of_device(device: &Device, identity: &Identity) -> Vec<(&'static str, Value)> {
    let family = identity.os.family;
    let version = identity.os.version.as_str();
    let is_phone = device.kind == DeviceKind::Android;
    let mut told = vec![
        ("platform", platform(family, version, &device.model)),
        (
            "gpu",
            json!({
                "unmasked_vendor": device.gpu.vendor,
                "unmasked_renderer": device.gpu.renderer,
            }),
        ),
        ("webgpu", json!({ "info": webgpu(&device.gpu) })),
        ("battery", battery(device.battery)),
        ("media", inputs(device)),
        ("speech", json!({ "voices": voices(device.kind) })),
        (
            "network",
            json!({
                "effective_type": "4g",
                "http_rtt_ms": 50,
                "downlink_mbps": 10,
                "save_data": false,
            }),
        ),
        ("theme", json!({ "prefers_dark": false })),
    ];
    if is_phone {
        told.push(("input", json!({ "pointer_type": "coarse", "hover": false })));
        told.push(("gl_extensions", json!(PHONE_EXTENSIONS)));
        if device.gpu.renderer.starts_with("Mali") {
            told.push(("gl_limits", json!({ "MAX_TEXTURE_SIZE": 8192 })));
        }
    } else {
        told.push(("keyboard", json!({ "layout_map": keyboard() })));
    }
    told
}

/// What the headers `Sec-CH-UA-*` tell too.
fn platform(family: OsFamily, version: &str, model: &str) -> Value {
    let (name, architecture, bitness, version) = match family {
        // The number Windows gives itself inside.
        OsFamily::Windows if version == "10" => ("Windows", "x86", "64", "10.0.0".to_owned()),
        OsFamily::Windows => ("Windows", "x86", "64", "19.0.0".to_owned()),
        OsFamily::Macos => ("macOS", "arm", "64", format!("{version}.0")),
        OsFamily::Linux => ("Linux", "x86", "64", String::new()),
        OsFamily::Android => ("Android", "", "", format!("{version}.0.0")),
    };
    let is_phone = family == OsFamily::Android;
    json!({
        "name": name,
        "navigator_platform": family.platform(),
        "version": version,
        "architecture": architecture,
        "bitness": bitness,
        "model": model,
        "mobile": is_phone,
        "form_factors": [if is_phone { "Mobile" } else { "Desktop" }],
        "wow64": false,
    })
}

/// The maker and the family of the card, as `GPUAdapterInfo` tells them.
fn webgpu(gpu: &Gpu) -> Value {
    const FAMILIES: [(&str, &str, &str); 19] = [
        ("RTX 50", "nvidia", "blackwell"),
        ("RTX 40", "nvidia", "lovelace"),
        ("RTX 30", "nvidia", "ampere"),
        ("RTX 20", "nvidia", "turing"),
        ("GTX 16", "nvidia", "turing"),
        ("GTX 10", "nvidia", "pascal"),
        ("NVIDIA", "nvidia", ""),
        ("RX 9", "amd", "rdna-4"),
        ("RX 7", "amd", "rdna-3"),
        ("RX 6", "amd", "rdna-2"),
        ("RX 5", "amd", "gcn-4"),
        ("Radeon", "amd", "gcn-5"),
        ("Iris(R) Xe", "intel", "gen-12lp"),
        ("UHD Graphics 7", "intel", "gen-12lp"),
        ("Intel", "intel", "gen-9"),
        ("Apple", "apple", "metal-3"),
        ("Adreno (TM) 7", "qualcomm", "adreno-7xx"),
        ("Adreno", "qualcomm", "adreno-6xx"),
        ("Mali", "arm", "valhall"),
    ];
    let known = FAMILIES
        .iter()
        .find(|(words, _, _)| gpu.name().contains(words));
    let (vendor, family) = known.map_or(("", ""), |(_, vendor, family)| (*vendor, *family));
    let subgroup = if vendor == "intel" { 8 } else { 32 };
    json!({
        "vendor": vendor,
        "architecture": family,
        "subgroup_min_size": subgroup,
        "subgroup_max_size": 32,
    })
}

fn battery(charge: Option<u8>) -> Value {
    match charge {
        None => json!({ "present": false }),
        Some(charge) => json!({
            "present": true,
            "charging": false,
            "level": f64::from(charge) / 100.,
            // Six hours for a full one.
            "discharging_time_seconds": u32::from(charge) * 216,
        }),
    }
}

/// Pages learn the names only from a person who lets them listen.
fn inputs(device: &Device) -> Value {
    let (microphone, speaker) = match device.kind {
        DeviceKind::Mac => (
            "MacBook Pro Microphone (Built-in)",
            "MacBook Pro Speakers (Built-in)",
        ),
        DeviceKind::Linux => (
            "Built-in Audio Analog Stereo",
            "Built-in Audio Analog Stereo",
        ),
        DeviceKind::Android => ("Speakerphone", "Speakerphone"),
        DeviceKind::This | DeviceKind::Windows => (
            "Microphone (Realtek(R) Audio)",
            "Speakers (Realtek(R) Audio)",
        ),
    };
    let mut devices = Vec::new();
    for count in 0..device.microphones {
        let group = format!("sound-{count}");
        devices.push(json!({ "kind": "audioinput", "label": microphone, "group": group }));
    }
    for count in 0..device.cameras {
        let (label, facing) = match (device.kind, count) {
            (DeviceKind::Android, 0) => ("camera 1, facing front".to_owned(), "user"),
            (DeviceKind::Android, _) => (
                format!("camera {}, facing back", (count - 1) * 2),
                "environment",
            ),
            (DeviceKind::Mac, _) => ("FaceTime HD Camera".to_owned(), "user"),
            _ => ("Integrated Camera".to_owned(), "user"),
        };
        let group = format!("camera-{count}");
        devices.push(
            json!({ "kind": "videoinput", "label": label, "group": group, "facing": facing }),
        );
    }
    devices.push(json!({ "kind": "audiooutput", "label": speaker, "group": "sound-0" }));
    json!({
        "audioinput_count": device.microphones,
        "videoinput_count": device.cameras,
        "audiooutput_count": 1,
        "devices": devices,
    })
}

fn voices(kind: DeviceKind) -> Vec<Value> {
    let local: &[(&str, &str)] = match kind {
        DeviceKind::This | DeviceKind::Windows => &WINDOWS_VOICES,
        DeviceKind::Mac => &MAC_VOICES,
        DeviceKind::Linux => &[],
        DeviceKind::Android => &ANDROID_VOICES,
    };
    // A phone speaks by itself.
    let remote: &[(&str, &str)] = if kind == DeviceKind::Android {
        &[]
    } else {
        &GOOGLE_VOICES
    };
    let here = local.iter().map(|voice| (voice, true));
    let voices = here.chain(remote.iter().map(|voice| (voice, false)));
    let voices = voices.enumerate().map(|(ix, ((name, lang), is_local))| {
        json!({ "name": name, "lang": lang, "local_service": is_local, "default": ix == 0 })
    });
    voices.collect()
}

/// This computer draws the letters, so what it does not have is drawn with what it has.
fn generic_fonts(kind: DeviceKind) -> Value {
    let (sans, serif, mono, cursive, fantasy) = match kind {
        DeviceKind::Mac => ("Helvetica", "Times", "Menlo", "Apple Chancery", "Papyrus"),
        DeviceKind::Linux | DeviceKind::Android => {
            ("Arial", "Times New Roman", "Courier New", "Arial", "Arial")
        }
        DeviceKind::This | DeviceKind::Windows => (
            "Arial",
            "Times New Roman",
            "Consolas",
            "Comic Sans MS",
            "Impact",
        ),
    };
    json!({
        "sans-serif": sans,
        "serif": serif,
        "monospace": mono,
        "cursive": cursive,
        "fantasy": fantasy,
    })
}

/// The keys of the layout most sites expect; the real one may tell where the person is from.
fn keyboard() -> Map<String, Value> {
    const SIGNS: [(&str, &str); 12] = [
        ("Backquote", "`"),
        ("Minus", "-"),
        ("Equal", "="),
        ("BracketLeft", "["),
        ("BracketRight", "]"),
        ("Backslash", "\\"),
        ("IntlBackslash", "\\"),
        ("Semicolon", ";"),
        ("Quote", "'"),
        ("Comma", ","),
        ("Period", "."),
        ("Slash", "/"),
    ];
    let letters =
        ('A'..='Z').map(|key| (format!("Key{key}"), key.to_ascii_lowercase().to_string()));
    let digits = ('0'..='9').map(|key| (format!("Digit{key}"), key.to_string()));
    let signs = SIGNS.map(|(key, sign)| (key.to_owned(), sign.to_owned()));
    let keys = letters.chain(digits).chain(signs);
    keys.map(|(key, sign)| (key, json!(sign))).collect()
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use hp_domain::identity::{Os, ScreenSize};
    use hp_domain::profile::LaunchOptions;

    use super::*;
    use crate::launch::tests::{identity, launch};

    fn device(kind: DeviceKind, model: &str, renderer: &str) -> Identity {
        let mut identity = identity(Machine::AliasMode {
            cores: Some(8),
            memory: Some(8),
            fonts: vec!["Arial".into(); 200],
        });
        identity.os = Os {
            family: kind.family().unwrap(),
            version: "15".into(),
        };
        identity.screen = Some(ScreenSize {
            width: 412,
            height: 915,
        });
        identity.device = Some(Device {
            kind,
            model: model.into(),
            gpu: Gpu {
                vendor: "ARM".into(),
                renderer: renderer.into(),
            },
            density: 26_250,
            battery: Some(50),
            cameras: 2,
            microphones: 1,
        });
        identity
    }

    #[test]
    fn a_phone_is_a_phone_everywhere() {
        let identity = device(DeviceKind::Android, "Pixel 8", "Mali-G715");
        let options = LaunchOptions::default();
        let machine = describe(&launch(&identity, &options));
        assert!(is_needed(&identity));
        let agent = machine["browser"]["user_agent"].as_str().unwrap();
        assert!(agent.contains("Android 10; K") && agent.contains("Chrome/159.0.0.0 Mobile"));
        let platform = &machine["platform"];
        assert_eq!(platform["mobile"], true);
        assert_eq!(platform["model"], "Pixel 8");
        assert_eq!(platform["version"], "15.0.0");
        assert_eq!(platform["navigator_platform"], "Linux armv81");
        assert_eq!(machine["screen"]["avail_height"], 915);
        assert_eq!(machine["screen"]["device_pixel_ratio"], 2.625);
        assert_eq!(machine["input"]["pointer_type"], "coarse");
        assert_eq!(machine["webgpu"]["info"]["vendor"], "arm");
        assert_eq!(machine["media"]["videoinput_count"], 2);
        assert_eq!(machine["memory"]["total_bytes"], 8 * GIBIBYTE);
        assert_eq!(machine["locale"]["timezone"], "Europe/Berlin");
    }

    #[test]
    fn a_machine_fits_a_command_line() {
        // Windows takes 32767 characters, and the engine gives its children the same again.
        for kind in [DeviceKind::Mac, DeviceKind::Windows, DeviceKind::Linux] {
            let identity = device(kind, "", "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, x)");
            let options = LaunchOptions::default();
            let machine = describe(&launch(&identity, &options)).to_string();
            let coded = base64::engine::general_purpose::STANDARD.encode(machine);
            assert!(coded.len() < 24_000, "{kind:?}: {}", coded.len());
        }
    }

    #[test]
    fn this_computer_with_other_words_keeps_its_own_things() {
        let mut identity = identity(Machine::ALIASMODE);
        assert!(!is_needed(&identity));
        identity.user_agent = Some("Mozilla/5.0 (Windows NT 10.0) Chrome/1.0.0.0".into());
        let options = LaunchOptions::default();
        let machine = describe(&launch(&identity, &options));
        let agent = "Mozilla/5.0 (Windows NT 10.0) Chrome/159.0.0.0";
        assert_eq!(machine["browser"]["user_agent"], agent);
        for missing in ["gpu", "platform", "battery", "cpu"] {
            assert!(machine.get(missing).is_none(), "{missing}");
        }
    }
}
