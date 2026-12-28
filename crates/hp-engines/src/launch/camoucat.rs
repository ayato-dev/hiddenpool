//! Camoucat (02 §7): the fingerprint goes into the environment, cut into pieces.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io;
use std::path::Path;

use hp_domain::identity::{Device, DeviceKind, Identity, OsFamily, WebRtc, user_agent};
use hp_domain::profile::{EngineId, Startup, WindowSize};
use hp_platform::files::replace;
use hp_platform::process::{SpawnSpec, environment_without};
use serde_json::{Map, Value, json};

use super::{Launch, files, has_chip_of_apple, is_unwanted};

/// The longest piece the browser reads, in units of UTF-16.
const PIECE: usize = 2047;
/// The browser refuses a site without asking.
const BLOCK: u8 = 2;
/// The browser asks the person.
const ASK: u8 = 0;
/// How much of the web it keeps on the disk, in KB: as much as Firefox does where it does not look
/// at the size of the disk.
const CACHE_KB: u32 = 256_000;
/// Where the browser stores the place of its window.
const WINDOW: &str = "chrome://browser/content/browser.xhtml";
/// What a window is wider and higher than the browser is told: on Windows it has borders nobody sees,
/// and pages count them.
const BORDERS: (u32, u32) = if cfg!(windows) { (16, 8) } else { (0, 0) };
/// The processor a page finds when it looks at how the browser counts.
const INTEL: u8 = 1;
const ARM: u8 = 3;

/// For a browser nobody may see: no window and no picture in the Dock.
#[cfg(target_os = "macos")]
pub const UNSEEN: &str = "-headless";

pub fn prepare(launch: &Launch<'_>, cores: u16, fonts: &[String]) -> io::Result<SpawnSpec> {
    let data = launch.data();
    let prefs = prefs(launch.identity, launch.point().is_some());
    // What the browser has saved would win over what it is given.
    let mut names: Vec<&str> = prefs.keys().map(String::as_str).collect();
    // See `begins_anew`: only what this browser says at its end counts.
    names.push("browser.sessionstore.resume_session_once");
    files::drop_prefs(&data.join("prefs.js"), &names)?;
    replace(&data.join("user.js"), user_js(launch).as_bytes())?;

    let config = config(launch, cores, fonts);
    let mut env = environment_without(is_unwanted);
    env.extend(pieces("CAMOU_CONFIG", &Value::Object(config).to_string()));
    env.extend(pieces(
        "CAMOU_PREFS",
        &ascii(&Value::Object(prefs).to_string()),
    ));
    env.push(("MOZ_DISABLE_SAFE_MODE_KEY".into(), "1".into()));

    let mut args = vec![
        OsString::from("-no-remote"),
        "-profile".into(),
        data.clone().into(),
        // Otherwise the process we start only starts another one and ends.
        "-wait-for-browser".into(),
    ];
    if let Some(window) = launch.window() {
        let width = window.width.saturating_sub(BORDERS.0);
        let height = window.height.saturating_sub(BORDERS.1);
        args.extend(["-width".into(), width.to_string().into()]);
        args.extend(["-height".into(), height.to_string().into()]);
        place(launch, window, &data.join("xulstore.json"))?;
    }
    if launch.hands.has_channel() {
        args.push("-juggler-pipe".into());
    }
    // Otherwise the system writes the titles of its windows down, outside the profile.
    #[cfg(target_os = "macos")]
    args.extend(["-ApplePersistence".into(), "NO".into()]);
    #[cfg(target_os = "macos")]
    if launch.is_unseen {
        args.push(UNSEEN.into());
        // Without a window it does not look for the monitor and makes one up.
        if let Some(monitor) = launch.monitor {
            let screen = monitor.css_size();
            let size = [("WIDTH", screen.width), ("HEIGHT", screen.height)];
            env.extend(size.map(|(side, dots)| {
                (
                    format!("MOZ_HEADLESS_{side}").into(),
                    dots.to_string().into(),
                )
            }));
        }
    }
    // A page without a flag of its own is lost: the browser skips whatever follows a flag it
    // does not know, and `-wait-for-browser` is only for its first process.
    args.extend(launch.pages().flat_map(|page| ["-url".into(), page.into()]));
    Ok(SpawnSpec {
        program: launch.executable.to_path_buf(),
        args,
        env,
    })
}

/// There is no argument for the place of a window, only the file the browser stores it in. Where the
/// person has left it, it stays, unless that is above the free part of the screen.
fn place(launch: &Launch<'_>, window: WindowSize, file: &Path) -> io::Result<()> {
    // On Windows it is told in points of the monitor.
    let real = launch.monitor.filter(|_| cfg!(windows));
    let scale = real.map_or(1., |monitor| f64::from(monitor.scale_percent) / 100.);
    let [x, y] = [window.x, window.y].map(|side| (f64::from(side) * scale).round());
    files::change_json(file, |stored| {
        let left_at = stored.get(WINDOW).and_then(|window| {
            let top = window["main-window"]["screenY"].as_str()?;
            top.parse::<f64>().ok()
        });
        if launch.options.window.is_none() && left_at.is_some_and(|top| top >= y) {
            return;
        }
        for (side, place) in [("screenX", x), ("screenY", y)] {
            let place = json!(place.to_string());
            files::set(stored, &[WINDOW, "main-window", side], place);
        }
    })
}

/// What pages are told. The graphics card and the voices are those of the computer, so they
/// are not named, and neither is the screen as long as it is the monitor.
fn config(launch: &Launch<'_>, cores: u16, fonts: &[String]) -> Map<String, Value> {
    let mut config = Map::new();
    let mut set = |key: &str, value: Value| {
        config.insert(key.to_owned(), value);
    };
    set("navigator.hardwareConcurrency", json!(cores));
    if !fonts.is_empty() {
        set("fonts", json!(fonts));
    }
    if let Some(screen) = launch.other_screen() {
        set("screen.width", json!(screen.width));
        set("screen.height", json!(screen.height));
    }
    if let Some(device) = &launch.identity.device {
        for (key, value) in of_device(device) {
            set(key, value);
        }
    }
    if launch.identity.device.is_some() || launch.identity.user_agent.is_some() {
        for (key, value) in introduction(launch) {
            set(key, value);
        }
    }
    if let Some(point) = launch.point() {
        let (latitude, longitude) = point.degrees();
        set("geolocation:latitude", json!(latitude));
        set("geolocation:longitude", json!(longitude));
        set("geolocation:accuracy", json!(f64::from(launch.accuracy())));
    }
    if let Some(geo) = &launch.identity.geo {
        let main = geo.languages.first().map_or("", String::as_str);
        let (language, region) = main.split_once('-').unwrap_or((main, ""));
        set("locale:language", json!(language));
        if !region.is_empty() {
            set("locale:region", json!(region));
        }
        set("locale:all", json!(geo.languages.join(", ")));
        set("timezone", json!(geo.time_zone));
    }
    config
}

/// How the browser introduces itself, to scripts and in the headers.
fn introduction(launch: &Launch<'_>) -> [(&'static str, Value); 5] {
    let identity = launch.identity;
    let own = identity.user_agent.as_deref();
    let agent = user_agent(own, &identity.os, &EngineId::CAMOUCAT, launch.version);
    let (version, system) = match identity.os.family {
        OsFamily::Windows => ("5.0 (Windows)", "Windows NT 10.0; Win64; x64"),
        OsFamily::Macos => ("5.0 (Macintosh)", "Intel Mac OS X 10.15"),
        OsFamily::Linux | OsFamily::Android | OsFamily::Ios => ("5.0 (X11)", "Linux x86_64"),
    };
    [
        ("navigator.userAgent", json!(agent)),
        ("headers.User-Agent", json!(agent)),
        ("navigator.appVersion", json!(version)),
        ("navigator.oscpu", json!(system)),
        ("navigator.platform", json!(identity.os.family.platform())),
    ]
}

/// What a device that is not this computer has. Firefox does not tell of batteries.
fn of_device(device: &Device) -> Vec<(&'static str, Value)> {
    let depth = if device.kind == DeviceKind::Mac {
        30
    } else {
        24
    };
    vec![
        ("webGl:vendor", json!(device.gpu.vendor)),
        ("webGl:renderer", json!(device.gpu.renderer)),
        ("screen.colorDepth", json!(depth)),
        ("screen.pixelDepth", json!(depth)),
        ("mediaDevices:enabled", json!(true)),
        ("mediaDevices:micros", json!(device.microphones)),
        ("mediaDevices:webcams", json!(device.cameras)),
        ("mediaDevices:speakers", json!(1)),
        // The screen here may answer to fingers.
        ("navigator.maxTouchPoints", json!(0)),
        // The voices of this computer would tell its system.
        ("voices:blockIfNotDefined", json!(true)),
        ("voices", voices(device.kind)),
    ]
}

/// The addresses are those the Firefox of the system gives its voices: a Mac has a name of its own
/// for each, Windows only the words a person reads.
fn voices(kind: DeviceKind) -> Value {
    const WINDOWS: [(&str, &str); 2] = [
        ("Microsoft David - English (United States)", "en-US"),
        ("Microsoft Zira - English (United States)", "en-US"),
    ];
    const MAC: [(&str, &str); 4] = [
        ("Samantha", "en-US"),
        ("Daniel", "en-GB"),
        ("Anna", "de-DE"),
        ("Thomas", "fr-FR"),
    ];
    let voices: &[(&str, &str)] = match kind {
        DeviceKind::Mac => &MAC,
        DeviceKind::Linux => &[],
        _ => &WINDOWS,
    };
    let voices = voices.iter().enumerate().map(|(ix, (name, lang))| {
        let address = if kind == DeviceKind::Mac {
            format!("urn:moz-tts:osx:com.apple.voice.compact.{lang}.{name}")
        } else {
            format!("urn:moz-tts:sapi:{name}?{lang}")
        };
        json!({
            "name": name,
            "lang": lang,
            "voiceUri": address,
            "isDefault": ix == 0,
            "isLocalService": true,
        })
    });
    voices.collect()
}

/// What a page of styles would tell of the system behind the browser.
fn looks(kind: DeviceKind) -> Vec<(String, Value)> {
    // Behind marked words. On a Mac a person chooses it, so there is no usual one.
    let marked = match kind {
        DeviceKind::Mac => None,
        DeviceKind::Linux => Some("#3584e4"),
        _ => Some("#0078d7"),
    };
    let marked = marked.into_iter().flat_map(|color| {
        [
            ("ui.highlight", json!(color)),
            ("ui.highlighttext", json!("#ffffff")),
            ("ui.selecteditem", json!(color)),
            ("ui.selecteditemtext", json!("#ffffff")),
            // Otherwise the colour a person has given to their Mac.
            ("widget.non-native-theme.use-theme-accent", json!(false)),
        ]
    });
    // Only the Firefox of a Mac knows this word.
    let is_mac = kind == DeviceKind::Mac;
    let smoothing = ("layout.css.osx-font-smoothing.enabled", json!(is_mac));
    // With a mouse a Mac gives the bar a place of its own, and there it lies over the page.
    let is_told_here = cfg!(target_os = "macos") && !is_mac;
    let bar = is_told_here.then(|| ("ui.useOverlayScrollbars", json!(1)));
    // The screen here may answer to fingers. A mouse is a 2, and its pointer over a link a 4.
    let mouse = [
        ("dom.w3c_touch_events.enabled", json!(0)),
        ("ui.primaryPointerCapabilities", json!(6)),
        ("ui.allPointerCapabilities", json!(6)),
    ];
    let looks = marked.chain([smoothing]).chain(bar).chain(mouse);
    looks
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

/// Preferences that belong to the fingerprint. They are not saved in the profile.
fn prefs(identity: &Identity, may_ask: bool) -> Map<String, Value> {
    let geo = identity.geo.as_ref();
    let mut prefs = Map::new();
    let answer = if may_ask { ASK } else { BLOCK };
    prefs.insert("permissions.default.geo".to_owned(), json!(answer));
    if let Some(device) = &identity.device {
        prefs.extend(looks(device.kind));
        if device.kind == DeviceKind::Mac {
            let processor = if has_chip_of_apple(&device.gpu) {
                ARM
            } else {
                INTEL
            };
            prefs.insert("general.cpu_identity".to_owned(), json!(processor));
        }
    }
    if let Some(main) = geo.and_then(|geo| geo.languages.first()) {
        prefs.insert("intl.locale.requested".to_owned(), json!(main));
        if let Some((_, region)) = main.split_once('-') {
            prefs.insert("browser.search.region".to_owned(), json!(region));
        }
    }
    prefs
}

/// Written anew before every start. A preference stays in the profile once it was there, so
/// each is written in both of its states.
fn user_js(launch: &Launch<'_>) -> String {
    let startup = if launch.options.startup == Startup::RestoreLast {
        3
    } else {
        1
    };
    let network = launch.network;
    let prefs = [
        // One proxy and no way around it. Names are looked up behind it.
        ("network.proxy.type", json!(1)),
        ("network.proxy.socks", json!("127.0.0.1")),
        ("network.proxy.socks_port", json!(network.port)),
        ("network.proxy.socks_version", json!(5)),
        ("network.proxy.socks5_remote_dns", json!(true)),
        ("network.proxy.socks_remote_dns", json!(true)),
        ("network.proxy.no_proxies_on", json!("")),
        ("network.proxy.allow_hijacking_localhost", json!(true)),
        ("network.proxy.failover_direct", json!(false)),
        ("network.proxy.allow_bypass", json!(false)),
        // Firefox prefers each of these to the one above, and remembers what was typed into its
        // settings or has come with the data of a profile.
        ("network.proxy.http", json!("")),
        ("network.proxy.http_port", json!(0)),
        ("network.proxy.ssl", json!("")),
        ("network.proxy.ssl_port", json!(0)),
        ("network.proxy.system_wpad", json!(false)),
        ("network.proxy.autoconfig_url", json!("")),
        (
            "media.peerconnection.ice.obfuscate_host_addresses",
            json!(true),
        ),
        ("network.trr.mode", json!(5)),
        ("network.dns.disablePrefetch", json!(true)),
        ("network.dns.blockDotOnion", json!(!network.onion)),
        // This browser cannot send HTTP/3 through a proxy.
        ("network.http.http3.enable", json!(false)),
        (
            "media.peerconnection.ice.proxy_only",
            json!(!launch.has_datagrams()),
        ),
        (
            "media.peerconnection.enabled",
            json!(launch.identity.webrtc != WebRtc::Off),
        ),
        // Where this computer is, neither the system nor a service that knows the networks
        // around it may say, whatever a site was allowed before. A place of ours needs neither.
        ("geo.provider.use_corelocation", json!(false)),
        ("geo.provider.ms-windows-location", json!(false)),
        ("geo.provider.network.scan", json!(false)),
        ("geo.provider.network.url", json!("")),
        // A page in a window nobody sees would fall asleep.
        (
            "widget.windows.window_occlusion_tracking.enabled",
            json!(!launch.hands.has_channel()),
        ),
        // No question may stand in the way of closing or starting.
        ("browser.tabs.warnOnClose", json!(false)),
        ("browser.warnOnQuit", json!(false)),
        ("browser.warnOnQuitShortcut", json!(false)),
        ("browser.sessionstore.warnOnQuit", json!(false)),
        ("browser.shell.checkDefaultBrowser", json!(false)),
        ("toolkit.startup.max_resumed_crashes", json!(-1)),
        // Packages in the folder of the profile are extensions, without a question. New ones
        // are looked for at every start, and only the program updates them.
        ("xpinstall.signatures.required", json!(false)),
        ("extensions.startupScanScopes", json!(1)),
        ("extensions.enabledScopes", json!(5)),
        ("extensions.autoDisableScopes", json!(0)),
        ("extensions.update.enabled", json!(false)),
        // An extension with an interface of its own making would have the rights of the browser.
        ("extensions.experiments.enabled", json!(false)),
        // The cache of an ordinary Firefox; Camoucat comes without one. By itself it would take up to
        // a gigabyte of a large disk, and that of a disposable profile is memory.
        ("browser.cache.memory.enable", json!(true)),
        ("browser.cache.disk_cache_ssl", json!(true)),
        ("browser.cache.disk.smart_size.enabled", json!(false)),
        ("browser.cache.disk.capacity", json!(CACHE_KB)),
        // Windows would keep the pages a person visits most in a menu of the taskbar, far from the
        // folder of the profile.
        ("browser.taskbar.lists.enabled", json!(false)),
        // And what they download in the list of recent files.
        ("browser.download.manager.addToRecentDocs", json!(false)),
        // The system keeps the notifications of sites, so the browser shows them itself.
        ("alerts.useSystemBackend", json!(false)),
        ("browser.download.folderList", json!(2)),
        ("browser.download.dir", json!(launch.downloads())),
        ("browser.startup.page", json!(startup)),
    ];
    let mut text =
        String::from("// HiddenPool writes this file before every start of the profile.\n");
    for (name, value) in prefs {
        // A JSON string is a string of JavaScript as well.
        // Writing into a String cannot fail.
        let _ = writeln!(text, "user_pref(\"{name}\", {value});");
    }
    text
}

/// `NAME_1`, `NAME_2`… Cut between characters: the browser reads each piece by itself.
fn pieces(name: &str, text: &str) -> Vec<(OsString, OsString)> {
    let mut pieces = vec![String::new()];
    let mut length = 0;
    for character in text.chars() {
        if length + character.len_utf16() > PIECE {
            pieces.push(String::new());
            length = 0;
        }
        length += character.len_utf16();
        if let Some(piece) = pieces.last_mut() {
            piece.push(character);
        }
    }
    pieces
        .into_iter()
        .enumerate()
        .map(|(ix, piece)| (format!("{name}_{}", ix + 1).into(), piece.into()))
        .collect()
}

/// The script that reads the preferences knows only the letters of ASCII.
fn ascii(json: &str) -> String {
    let mut text = String::with_capacity(json.len());
    for character in json.chars() {
        if character.is_ascii() {
            text.push(character);
        } else {
            for unit in character.encode_utf16(&mut [0; 2]) {
                // Writing into a String cannot fail.
                let _ = write!(text, "\\u{unit:04x}");
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use hp_domain::identity::{Geolocation, Gpu, Identity, Machine, Monitor, ScreenSize};
    use hp_domain::profile::{LaunchOptions, StartPage};
    use hp_domain::route::Point;

    use super::*;
    use crate::launch::Network;
    use crate::launch::tests::{self, NETWORK, identity, launch};

    fn machine() -> Machine {
        Machine::Camoucat {
            cores: 8,
            fonts: vec!["Arial".to_owned(), "Segoe UI".to_owned()],
        }
    }

    #[test]
    fn pages_are_told_what_the_identity_says() {
        let identity = identity(machine());
        let options = LaunchOptions::default();
        let network = Network {
            exit: Some([198, 51, 100, 20].into()),
            ..NETWORK.clone()
        };
        let launch = Launch {
            network: &network,
            ..launch(&identity, &options)
        };
        let config = config(&launch, 8, &["Arial".to_owned()]);
        assert_eq!(
            Value::Object(config),
            json!({
                "navigator.hardwareConcurrency": 8,
                "fonts": ["Arial"],
                "locale:language": "de",
                "locale:region": "DE",
                "locale:all": "de-DE, de",
                "timezone": "Europe/Berlin",
            })
        );
        assert_eq!(
            Value::Object(prefs(&identity, false)),
            json!({
                "permissions.default.geo": 2,
                "intl.locale.requested": "de-DE",
                "browser.search.region": "DE",
            })
        );
        // Nothing is known: the browser keeps what the computer says.
        let silent = json!({ "navigator.hardwareConcurrency": 4 });
        let nobody = Identity {
            geo: None,
            ..identity
        };
        let launch = tests::launch(&nobody, &options);
        assert_eq!(Value::Object(super::config(&launch, 4, &[])), silent);
    }

    #[test]
    fn pages_are_told_what_a_person_has_chosen() {
        let mut identity = identity(machine());
        identity.webrtc = WebRtc::Off;
        identity.geo.as_mut().unwrap().geolocation = Geolocation::Exit;
        let network = Network {
            point: Some(Point::from_degrees(52.52, 13.4)),
            ..NETWORK.clone()
        };
        let options = LaunchOptions::default();
        let launch = Launch {
            network: &network,
            monitor: None,
            ..launch(&identity, &options)
        };
        let config = Value::Object(config(&launch, 8, &[]));
        assert_eq!(config["screen.width"], 1920);
        assert_eq!(config["geolocation:latitude"], 52.52);
        assert_eq!(config["geolocation:accuracy"], 141.);
        assert_eq!(
            prefs(&identity, launch.point().is_some())["permissions.default.geo"],
            ASK
        );
        let user = user_js(&launch);
        for line in [
            "user_pref(\"media.peerconnection.enabled\", false);\n",
            "user_pref(\"media.peerconnection.ice.proxy_only\", true);\n",
        ] {
            assert!(user.contains(line), "no {line}");
        }
    }

    #[test]
    fn a_mac_counts_like_the_processor_beside_its_card() {
        let mut identity = identity(machine());
        let processor =
            |identity: &Identity| prefs(identity, false).get("general.cpu_identity").cloned();
        assert_eq!(processor(&identity), None);
        for (renderer, wanted) in [
            ("Apple M1, or similar", ARM),
            ("Radeon R9 200 Series, or similar", INTEL),
            ("Intel(R) HD Graphics 400, or similar", INTEL),
        ] {
            identity.device = Some(Device {
                kind: DeviceKind::Mac,
                model: String::new(),
                gpu: Gpu {
                    vendor: String::new(),
                    renderer: renderer.to_owned(),
                },
                density: 20_000,
                battery: None,
                cameras: 1,
                microphones: 1,
            });
            assert_eq!(processor(&identity), Some(json!(wanted)), "{renderer}");
        }
    }

    #[test]
    fn a_voice_has_the_address_its_firefox_gives_it() {
        let first = |kind| voices(kind)[0]["voiceUri"].clone();
        assert_eq!(
            first(DeviceKind::Windows),
            "urn:moz-tts:sapi:Microsoft David - English (United States)?en-US"
        );
        assert_eq!(
            first(DeviceKind::Mac),
            "urn:moz-tts:osx:com.apple.voice.compact.en-US.Samantha"
        );
        assert_eq!(voices(DeviceKind::Linux), json!([]));
    }

    #[test]
    fn styles_do_not_tell_of_another_system() {
        let looks = |kind| Value::Object(looks(kind).into_iter().collect());
        let smoothing = "layout.css.osx-font-smoothing.enabled";
        let of_a_mac = json!({
            smoothing: true,
            "dom.w3c_touch_events.enabled": 0,
            "ui.primaryPointerCapabilities": 6,
            "ui.allPointerCapabilities": 6,
        });
        assert_eq!(looks(DeviceKind::Mac), of_a_mac);
        let windows = looks(DeviceKind::Windows);
        assert_eq!(windows[smoothing], false);
        assert_eq!(windows["ui.highlight"], "#0078d7");
        // This computer looks as it does.
        let prefs = prefs(&identity(machine()), false);
        assert!(!prefs.contains_key(smoothing));
    }

    #[test]
    fn pieces_join_into_the_text_again() {
        let text = format!("{}😀{}", "я".repeat(PIECE - 1), "x".repeat(3000));
        let pieces = pieces("CAMOU_CONFIG", &text);
        assert_eq!(pieces.len(), 3);
        assert_eq!(pieces[0].0, "CAMOU_CONFIG_1");
        assert_eq!(pieces[2].0, "CAMOU_CONFIG_3");
        let mut joined = String::new();
        for (_, piece) in &pieces {
            let piece = piece.to_str().unwrap();
            assert!(piece.encode_utf16().count() <= PIECE);
            joined.push_str(piece);
        }
        assert_eq!(joined, text);
    }

    #[test]
    fn letters_outside_ascii_are_written_by_their_numbers() {
        let json = json!({ "a": "é😀" }).to_string();
        let text = ascii(&json);
        assert!(text.is_ascii());
        assert_eq!(
            serde_json::from_str::<Value>(&text).unwrap(),
            json!({ "a": "é😀" })
        );
    }

    /// The window of a Mac begins below the menu bar.
    #[test]
    fn a_window_opens_where_the_screen_of_the_device_is_free() {
        let dir = tempfile::tempdir().unwrap();
        let mut identity = identity(machine());
        identity.os.family = OsFamily::Macos;
        identity.screen = Some(ScreenSize {
            width: 1440,
            height: 900,
        });
        let options = LaunchOptions::default();
        let launch = Launch {
            folder: dir.path(),
            monitor: Some(Monitor {
                width: 2400,
                height: 1350,
                scale_percent: 125,
            }),
            ..launch(&identity, &options)
        };
        let file = dir.path().join("browser").join("xulstore.json");
        std::fs::create_dir_all(dir.path().join("browser")).unwrap();
        let opens_at = |left_at: Value| {
            let before = json!({ WINDOW: { "main-window": left_at } });
            std::fs::write(&file, before.to_string()).unwrap();
            launch.prepare().unwrap();
            let stored: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            stored[WINDOW]["main-window"].clone()
        };
        let top = if cfg!(windows) { "31" } else { "25" };
        let free = json!({ "screenX": "0", "screenY": top, "width": "1280" });
        assert_eq!(opens_at(json!({ "width": "1280" })), free);
        let above = json!({ "screenX": "700", "screenY": "4", "width": "1280" });
        assert_eq!(opens_at(above), free);
        let below = json!({ "screenX": "700", "screenY": "90", "width": "1280" });
        assert_eq!(opens_at(below.clone()), below);
    }

    #[test]
    fn a_profile_is_prepared_on_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("профиль 1");
        let identity = identity(machine());
        let options = LaunchOptions {
            window: None,
            startup: Startup::Pages(vec![StartPage::new("https://a.example").unwrap()]),
            ..LaunchOptions::default()
        };
        let launch = Launch {
            folder: &folder,
            ..launch(&identity, &options)
        };
        std::fs::create_dir_all(folder.join("browser")).unwrap();
        let saved = folder.join("browser").join("prefs.js");
        std::fs::write(
            &saved,
            "user_pref(\"permissions.default.geo\", 1);\n\
             user_pref(\"browser.sessionstore.resume_session_once\", true);\n\
             user_pref(\"x\", 1);\n",
        )
        .unwrap();

        let spec = launch.prepare().unwrap();
        assert_eq!(
            std::fs::read_to_string(&saved).unwrap(),
            "user_pref(\"x\", 1);\n"
        );
        let user = std::fs::read_to_string(folder.join("browser").join("user.js")).unwrap();
        assert!(
            user.contains("user_pref(\"browser.startup.page\", 1);\n"),
            "{user}"
        );
        for line in [
            "user_pref(\"network.proxy.type\", 1);\n",
            "user_pref(\"network.proxy.socks_port\", 40123);\n",
            "user_pref(\"network.proxy.failover_direct\", false);\n",
            // Whatever stands in the data of the profile, no other proxy is asked.
            "user_pref(\"network.proxy.http\", \"\");\n",
            "user_pref(\"network.proxy.ssl_port\", 0);\n",
            "user_pref(\"network.proxy.system_wpad\", false);\n",
            // The pages a person visits most are nobody's business outside of the profile.
            "user_pref(\"browser.taskbar.lists.enabled\", false);\n",
            "user_pref(\"browser.download.manager.addToRecentDocs\", false);\n",
            "user_pref(\"alerts.useSystemBackend\", false);\n",
            // Nobody asks where this computer really is, even for a site that was allowed to know.
            "user_pref(\"geo.provider.use_corelocation\", false);\n",
            "user_pref(\"geo.provider.ms-windows-location\", false);\n",
            "user_pref(\"geo.provider.network.url\", \"\");\n",
            "user_pref(\"media.peerconnection.ice.proxy_only\", false);\n",
            "user_pref(\"extensions.experiments.enabled\", false);\n",
        ] {
            assert!(user.contains(line), "no {line}");
        }
        let end = if cfg!(windows) {
            r#"профиль 1\\downloads");"#
        } else {
            r#"профиль 1/downloads");"#
        };
        assert!(user.contains(end), "{user}");
        assert!(folder.join("downloads").is_dir());
        // Without its flag the browser would not open the page.
        assert!(
            spec.args
                .ends_with(&["-url".into(), "https://a.example/".into()])
        );
        let config = spec.env.iter().find(|(name, _)| name == "CAMOU_CONFIG_1");
        assert!(config.is_some());
        assert!(!spec.env.iter().any(|(name, _)| name == "HTTP_PROXY"));
    }
}
