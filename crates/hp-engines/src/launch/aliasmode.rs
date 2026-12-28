//! `AliasMode` (02 §6): the fingerprint goes into the arguments, see [`machine`].

mod machine;

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hp_domain::host::NAMELESS;
use hp_domain::identity::{DeviceKind, OsFamily};
use hp_domain::profile::Startup;
use hp_platform::process::{SpawnSpec, environment_without};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use super::{Launch, files, is_unwanted};

/// The browser refuses a site without asking.
const BLOCK: u8 = 2;
/// The browser asks the person.
const ASK: u8 = 3;
/// Single sites that have been allowed to know the place, exactly or roughly.
const ALLOWED_PLACES: [&str; 2] = [
    "profile.content_settings.exceptions.geolocation",
    "profile.content_settings.exceptions.geolocation_with_options",
];
/// Single sites that see the address of this computer in a call.
const SHOWN_TO: [&str; 2] = ["webrtc.ip_handling_url", "webrtc.local_ips_allowed_urls"];
const LABEL_LENGTH: usize = 64;
/// The screen here may answer to fingers, and that of another computer does not. A pointer as fine
/// as that of a mouse is a 4.
const WITHOUT_FINGERS: [&str; 2] = [
    "--touch-events=disabled",
    "--blink-settings=maxTouchPoints=0,availablePointerTypes=4",
];
/// What a phone has and a computer has not, and the other way round. Flags of Blink would do it
/// too, but Chromium complains about them in a bar above the page.
const PHONE: [&str; 3] = [
    "--touch-events=enabled",
    "--blink-settings=maxTouchPoints=5",
    "--enable-features=OrientationEvent,ContactsManager",
];
const NOT_OF_PHONE: [&str; 2] = ["EyeDropper", "WebHID"];
/// Sites bind sign-ins with these to a key that never leaves the computer, and in another one the
/// profile would be signed out. Without them it gets ordinary cookies. The first is the older way of
/// Google: sign-ins that are bound already go on without it.
const BINDS_NEW: &str = "EnableBoundSessionCredentials";
const BINDS: &str = "DeviceBoundSessions";
/// At every start Chromium makes a copy of itself for its own updates, which it does not get here. The
/// copy has the name of the profile, and after a forced end it stays outside of all our folders.
#[cfg(target_os = "macos")]
const COPY_OF_ITSELF: &str = "MacAppCodeSignClone";

/// Windows keeps the notifications of sites in a database of its own, far from the folder of the
/// profile. Without this the browser shows them itself.
#[cfg(not(target_os = "macos"))]
const NOTICES_OF_SYSTEM: &str = "SystemNotifications,NativeNotifications";

/// For a browser nobody may see. On Windows its window is beside every screen from the
/// beginning; the last position wins.
#[cfg(windows)]
pub const UNSEEN: &str = "--window-position=-32000,-32000";
/// A Mac brings windows back to the screen and shows every program in the Dock. This way there
/// is neither, and pages find the same browser.
#[cfg(target_os = "macos")]
pub const UNSEEN: &str = "--headless=new";

/// The empty word is a no, and the system reads it, not the browser. While the screen sleeps a
/// window never fades out to its end, and the profile would stay open after its last window.
/// Without windows the browser would take the empty word for one more page and end.
#[cfg(target_os = "macos")]
const WITHOUT_FADING: [&str; 2] = ["-NSAutomaticWindowAnimationsEnabled", ""];

pub fn prepare(
    launch: &Launch<'_>,
    cores: Option<u16>,
    memory: Option<u16>,
) -> io::Result<SpawnSpec> {
    let data = launch.data();
    std::fs::create_dir_all(data.join("Default"))?;
    files::patch_json(
        &data.join("Default").join("Preferences"),
        &preferences(launch),
    )?;
    let state = [
        // An extension must not keep the browser alive after its last window.
        ("background_mode.enabled", json!(false)),
        // See `begins_anew`: only what this browser says at its end counts.
        ("was.restarted", json!(false)),
    ];
    files::patch_json(&data.join("Local State"), &state)?;
    Ok(SpawnSpec {
        program: launch.executable.to_path_buf(),
        args: arguments(launch, cores, memory),
        env: environment_without(is_unwanted),
    })
}

fn preferences(launch: &Launch<'_>) -> Vec<(&'static str, Value)> {
    let downloads = json!(launch.downloads());
    let is_place_told = launch.point().is_some();
    let mut values = vec![
        // Without these two the browser complains after every forced end.
        ("profile.exit_type", json!("Normal")),
        ("profile.exited_cleanly", json!(true)),
        ("download.default_directory", downloads.clone()),
        ("savefile.default_directory", downloads),
        (
            "profile.default_content_setting_values.geolocation",
            json!(if is_place_told { ASK } else { BLOCK }),
        ),
        // A phone hands such files to another program and says so.
        (
            "plugins.always_open_pdf_externally",
            json!(launch.identity.kind().is_phone()),
        ),
    ];
    if !is_place_told {
        // A site that was allowed before would hear where this computer really is.
        values.extend(ALLOWED_PLACES.map(|allowed| (allowed, json!({}))));
    }
    if !launch.extensions.is_empty() {
        // With this protection on, Chromium passes over the extensions it is told about.
        values.push(("safebrowsing.enhanced", json!(false)));
    }
    // As in every Chrome: a call hides the address of this computer behind a made-up name. Any other
    // value shows it, or leaves a call only relays. Datagrams have no way past the proxy in either
    // case.
    let handling = if is_call_mute(launch) {
        "disable_non_proxied_udp"
    } else {
        "default"
    };
    values.push(("webrtc.ip_handling_policy", json!(handling)));
    values.extend(SHOWN_TO.map(|shown| (shown, json!([]))));
    if let Some(geo) = &launch.identity.geo {
        values.push(("intl.accept_languages", json!(geo.languages.join(","))));
    }
    values
}

/// Whether a call finds nothing but a relay it reaches by TCP. To a page that may use the microphone
/// it would show the addresses of this computer where no other one is told in their place.
fn is_call_mute(launch: &Launch<'_>) -> bool {
    launch.network.exit.is_none()
}

fn arguments(launch: &Launch<'_>, cores: Option<u16>, memory: Option<u16>) -> Vec<OsString> {
    let identity = launch.identity;
    let data = launch.data();
    #[cfg(target_os = "macos")]
    let data = hp_platform::paths::with_its_caches(&data);
    let mut place = OsString::from("--user-data-dir=");
    place.push(data);
    let mut args = vec![place];
    let mut add = |arg: String| args.push(arg.into());
    add("--no-first-run".to_owned());
    add("--no-default-browser-check".to_owned());
    if identity.is_drawn() {
        add(format!("--fingerprint={}", identity.seed.to_hex()));
        let platform = match identity.os.family {
            OsFamily::Windows | OsFamily::Android | OsFamily::Ios => "windows",
            OsFamily::Macos => "macos",
            OsFamily::Linux => "linux",
        };
        add(format!("--fingerprint-platform={platform}"));
        // The real graphics card: a page can measure it.
        add("--fingerprint-gpu-host".to_owned());
        if let Some(screen) = identity.screen {
            add(format!("--fingerprint-screen-width={}", screen.width));
            add(format!("--fingerprint-screen-height={}", screen.height));
        }
        // The engine draws one for the page, and its headers go on telling the real one.
        if let Some(monitor) = launch.monitor {
            let scale = f64::from(monitor.scale_percent) / 100.;
            add(format!("--force-device-scale-factor={scale}"));
        }
        if let Some(cores) = cores {
            add(format!("--fingerprint-hardware-concurrency={cores}"));
        }
        if let Some(memory) = memory {
            add(format!("--fingerprint-device-memory={memory}"));
        }
        if let Some(geo) = &identity.geo {
            add(format!("--fingerprint-locale={}", geo.languages.join(",")));
            add(format!("--fingerprint-timezone={}", geo.time_zone));
        }
    } else {
        let machine = STANDARD.encode(machine::describe(launch).to_string());
        add(format!("--apostate-profile={machine}"));
    }
    if identity.noise {
        // Being there is enough: any value would switch it on as well.
        add("--fingerprint-noise".to_owned());
    }
    let fingers: &[&str] = match identity.kind() {
        DeviceKind::This => &[],
        kind if kind.is_phone() => &PHONE,
        _ => &WITHOUT_FINGERS,
    };
    for arg in fingers {
        add((*arg).to_owned());
    }
    let mut without = vec![BINDS_NEW];
    if !has_bound_sessions(&launch.data()) {
        without.push(BINDS);
    }
    if identity.kind().is_phone() {
        without.extend(NOT_OF_PHONE);
    }
    #[cfg(target_os = "macos")]
    without.push(COPY_OF_ITSELF);
    #[cfg(not(target_os = "macos"))]
    without.push(NOTICES_OF_SYSTEM);
    // The browser reads only the last of such arguments.
    add(format!("--disable-features={}", without.join(",")));
    // Even when every site is refused: the person can still allow one in the browser.
    let exit = launch.network.point;
    let exit = exit.filter(|_| identity.can_name_places(OsFamily::HERE));
    if let Some(point) = launch.point().or(exit) {
        let (latitude, longitude) = point.degrees();
        add(format!(
            "--fingerprint-geolocation={latitude:.6},{longitude:.6},{}",
            launch.accuracy()
        ));
    }
    let network = launch.network;
    // One proxy and no way around it: `<-loopback>` takes back even the exception for this
    // computer.
    add(format!(
        "--proxy-server=socks5://127.0.0.1:{}",
        network.port
    ));
    add("--proxy-bypass-list=<-loopback>".to_owned());
    // Pages go to the proxy by name, but calls would look the names of their servers up on this
    // computer. The network process understands this address.
    add(format!(
        "--host-resolver-rules=MAP * {NAMELESS} , EXCLUDE 127.0.0.1"
    ));
    #[cfg(target_os = "macos")]
    add(crate::cookie_key::QUIET.to_owned());
    #[cfg(target_os = "macos")]
    if !launch.is_unseen {
        for arg in WITHOUT_FADING {
            add(arg.to_owned());
        }
    }
    // Otherwise a bar in every window says that such a flag is dangerous, and Windows keeps the
    // pages a person visits most in a menu of the taskbar. Pages do not see it.
    add("--test-type".to_owned());
    // Calls are told the address of the proxy. It stays what it was at the start, so a proxy that is
    // known to change its address is not told of, and then calls find nothing.
    if let Some(exit) = network.exit {
        add(format!("--fingerprint-webrtc-ip={exit}"));
    }
    if !launch.has_datagrams() {
        add("--disable-quic".to_owned());
    }
    if !launch.has_datagrams() || is_call_mute(launch) {
        add("--fingerprint-webrtc-udp=block".to_owned());
    }
    if !network.closed_ports.is_empty() {
        let ports: Vec<_> = network.closed_ports.iter().map(u16::to_string).collect();
        add(format!(
            "--aliasmode-closed-loopback-ports={}",
            ports.join(",")
        ));
    }
    add(format!("--aliasmode-window-label={}", label(launch.label)));
    if let Some(window) = launch.window() {
        add(format!("--window-size={},{}", window.width, window.height));
        add(format!("--window-position={},{}", window.x, window.y));
    }
    args.extend(extensions(launch.extensions));
    let mut add = |arg: String| args.push(arg.into());
    if launch.has_channel() {
        add("--remote-debugging-pipe".to_owned());
    }
    if launch.hands.has_channel() {
        // A page behind another window would fall asleep under the hand of an agent.
        add("--disable-backgrounding-occluded-windows".to_owned());
    }
    if launch.is_unseen {
        add(UNSEEN.to_owned());
        // Without a window it does not look for the monitor and makes one up.
        #[cfg(target_os = "macos")]
        if let Some(monitor) = launch.monitor {
            let scale = f64::from(monitor.scale_percent) / 100.;
            let (width, height) = (monitor.width, monitor.height);
            add(format!(
                "--screen-info={{{width}x{height} devicePixelRatio={scale}}}"
            ));
        }
    }
    if launch.options.startup == Startup::RestoreLast {
        add("--restore-last-session".to_owned());
    }
    if launch.phone().is_none() {
        args.extend(launch.pages().map(OsString::from));
    }
    args
}

/// Whether a site has bound a sign-in to this computer, as it could in versions up to 0.2.2: it lasts
/// only for as long as the browser renews it.
fn has_bound_sessions(data: &Path) -> bool {
    let has_any = |file: &PathBuf| {
        let file = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let any = "SELECT EXISTS (SELECT 1 FROM dbsc_session_tbl)";
        file.query_row(any, [], |row| row.get::<_, bool>(0))
    };
    let files = ["Network/Device Bound Sessions", "Device Bound Sessions"];
    let files = files.map(|file| data.join("Default").join(file));
    // One that something holds may have some.
    let mut there = files.iter().filter(|file| file.exists());
    there.any(|file| has_any(file).unwrap_or(true))
}

/// Chromium parts the folders at every comma, whatever stands around it.
fn extensions(folders: &[PathBuf]) -> Option<OsString> {
    let folders = folders.iter().map(|folder| folder.as_os_str());
    let (whole, parted): (Vec<_>, Vec<_>) =
        folders.partition(|folder| !folder.to_string_lossy().contains(','));
    if !parted.is_empty() {
        tracing::warn!(folders = ?parted, "extensions do not load from a folder with a comma");
    }
    if whole.is_empty() {
        return None;
    }
    let mut arg = OsString::from("--load-extension=");
    arg.push(whole.join(OsStr::new(",")));
    Some(arg)
}

/// In front of the title of every window; pages do not see it.
fn label(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && *c != '"')
        .take(LABEL_LENGTH)
        .collect();
    format!("{name} \u{2014} ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::Network;
    use crate::launch::tests::{identity, launch};
    use hp_domain::identity::{Device, Geolocation, Gpu, Identity, Machine, Monitor, WebRtc};
    use hp_domain::profile::{LaunchOptions, StartPage, WindowSize};
    use hp_domain::route::Point;

    fn args(options: &LaunchOptions) -> Vec<String> {
        let identity = identity(Machine::ALIASMODE);
        arguments(&launch(&identity, options), None, None)
            .into_iter()
            .map(|arg| arg.into_string().unwrap())
            .collect()
    }

    const PLACE: &str = "profile.default_content_setting_values.geolocation";

    /// What the browser reads in its settings under the `name`.
    fn told(launch: &Launch<'_>, name: &str) -> Option<Value> {
        let mut settings = preferences(launch).into_iter();
        settings.find_map(|(known, value)| (known == name).then_some(value))
    }

    #[test]
    fn what_a_person_has_chosen_goes_into_the_arguments() {
        let mut identity = identity(Machine::ALIASMODE);
        identity.webrtc = WebRtc::Connections;
        identity.geo.as_mut().unwrap().geolocation = Geolocation::Exit;
        let network = Network {
            point: Some(Point::from_degrees(52.52, -13.4)),
            ..crate::launch::tests::NETWORK.clone()
        };
        let options = LaunchOptions::default();
        let launch = Launch {
            network: &network,
            monitor: Some(Monitor {
                width: 3200,
                height: 1800,
                scale_percent: 125,
            }),
            ..launch(&identity, &options)
        };
        let args = arguments(&launch, Some(8), Some(4));
        for wanted in [
            "--fingerprint-hardware-concurrency=8",
            "--fingerprint-device-memory=4",
            "--force-device-scale-factor=1.25",
            #[cfg(not(target_os = "macos"))]
            "--fingerprint-geolocation=52.520000,-13.400000,141",
            // The proxy carries datagrams, but the person does not want them.
            "--fingerprint-webrtc-udp=block",
            // The screen is not the monitor: the window has to fit it.
            #[cfg(not(target_os = "macos"))]
            "--window-size=1920,1032",
            #[cfg(target_os = "macos")]
            "--window-size=1920,977",
        ] {
            assert!(
                args.iter().any(|arg| arg == wanted),
                "no {wanted} in {args:?}"
            );
        }
        let answer = if cfg!(target_os = "macos") {
            BLOCK
        } else {
            ASK
        };
        assert_eq!(told(&launch, PLACE), Some(json!(answer)));
        // Nobody knows where the exit is, so there is nothing to tell.
        let network = crate::launch::tests::NETWORK.clone();
        let launch = Launch {
            network: &network,
            ..launch
        };
        assert_eq!(told(&launch, PLACE), Some(json!(BLOCK)));
    }

    #[test]
    fn a_site_that_was_allowed_before_does_not_hear_the_real_place() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("browser/Default/Preferences");
        let allowed = json!({ "https://a.example:443,*": { "setting": 1 } });
        let old = json!({ "profile": { "content_settings": { "exceptions": {
            "geolocation": allowed, "geolocation_with_options": allowed, "notifications": allowed,
        } } } });
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, old.to_string()).unwrap();

        let mut identity = identity(Machine::ALIASMODE);
        let options = LaunchOptions::default();
        let exceptions = |identity: &Identity, network: &Network| {
            let launch = Launch {
                network,
                folder: dir.path(),
                ..launch(identity, &options)
            };
            let spec = launch.prepare().unwrap();
            let settings: Value =
                serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
            let named = spec.args.iter().any(|arg| {
                let arg = arg.to_string_lossy();
                arg.starts_with("--fingerprint-geolocation=")
            });
            (
                settings["profile"]["content_settings"]["exceptions"].clone(),
                named,
            )
        };
        let known = Network {
            point: Some(Point::from_degrees(52.52, 13.4)),
            ..crate::launch::tests::NETWORK.clone()
        };
        let can_name = !cfg!(target_os = "macos");
        if can_name {
            // The browser names the exit to it.
            identity.geo.as_mut().unwrap().geolocation = Geolocation::Exit;
            assert_eq!(exceptions(&identity, &known).0["geolocation"], allowed);
        }
        identity.geo.as_mut().unwrap().geolocation = Geolocation::Blocked;
        let emptied = json!({
            "geolocation": {}, "geolocation_with_options": {}, "notifications": allowed,
        });
        assert_eq!(exceptions(&identity, &known), (emptied.clone(), can_name));
        let unknown = &crate::launch::tests::NETWORK;
        assert_eq!(exceptions(&identity, unknown), (emptied, false));
    }

    fn device(kind: DeviceKind) -> Device {
        Device {
            kind,
            model: String::new(),
            gpu: Gpu {
                vendor: "ARM".to_owned(),
                renderer: "Mali-G715".to_owned(),
            },
            density: 26_250,
            battery: None,
            cameras: 2,
            microphones: 1,
        }
    }

    #[test]
    fn a_computer_that_was_a_phone_shows_pdf_files_again() {
        let mut identity = identity(Machine::ALIASMODE);
        let options = LaunchOptions::default();
        let name = "plugins.always_open_pdf_externally";
        assert_eq!(told(&launch(&identity, &options), name), Some(json!(false)));
        identity.device = Some(device(DeviceKind::Android));
        assert_eq!(told(&launch(&identity, &options), name), Some(json!(true)));
    }

    #[test]
    fn only_a_phone_and_this_computer_may_answer_to_fingers() {
        let mut identity = identity(Machine::ALIASMODE);
        let options = LaunchOptions::default();
        for (kind, fingers) in [
            (None, &[][..]),
            (Some(DeviceKind::Windows), &WITHOUT_FINGERS),
            (Some(DeviceKind::Mac), &WITHOUT_FINGERS),
            (Some(DeviceKind::Linux), &WITHOUT_FINGERS),
            (Some(DeviceKind::Android), &PHONE[..2]),
            (Some(DeviceKind::Iphone), &PHONE[..2]),
        ] {
            identity.device = kind.map(device);
            let args = arguments(&launch(&identity, &options), None, None);
            let args = args.iter().filter_map(|arg| arg.to_str());
            let is_told = |arg: &&str| arg.contains("touch-events") || arg.contains("Touch");
            let told: Vec<_> = args.filter(is_told).collect();
            assert_eq!(told, fingers, "{kind:?}");
        }
    }

    #[test]
    fn the_fingerprint_goes_into_the_arguments() {
        assert_eq!(
            args(&LaunchOptions::default()),
            [
                &format!(
                    "--user-data-dir={}",
                    std::path::Path::new(r"C:\p").join("browser").display()
                ),
                "--no-first-run",
                "--no-default-browser-check",
                "--fingerprint=07070707070707070707070707070707",
                "--fingerprint-platform=windows",
                "--fingerprint-gpu-host",
                "--fingerprint-screen-width=1920",
                "--fingerprint-screen-height=1080",
                "--force-device-scale-factor=1",
                "--fingerprint-locale=de-DE,de",
                "--fingerprint-timezone=Europe/Berlin",
                #[cfg(not(target_os = "macos"))]
                "--disable-features=EnableBoundSessionCredentials,DeviceBoundSessions,SystemNotifications,NativeNotifications",
                #[cfg(target_os = "macos")]
                "--disable-features=EnableBoundSessionCredentials,DeviceBoundSessions,MacAppCodeSignClone",
                "--proxy-server=socks5://127.0.0.1:40123",
                "--proxy-bypass-list=<-loopback>",
                "--host-resolver-rules=MAP * 192.0.2.1 , EXCLUDE 127.0.0.1",
                #[cfg(target_os = "macos")]
                "--use-mock-keychain",
                #[cfg(target_os = "macos")]
                "-NSAutomaticWindowAnimationsEnabled",
                #[cfg(target_os = "macos")]
                "",
                "--test-type",
                "--fingerprint-webrtc-udp=block",
                "--aliasmode-window-label=Shop 1 \u{2014} ",
            ]
        );
    }

    /// Without the browser that renews it a bound sign-in ends within minutes.
    #[test]
    fn a_sign_in_that_is_bound_already_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let (mut identity, options) = (identity(Machine::ALIASMODE), LaunchOptions::default());
        let without = |identity: &Identity| {
            let launch = Launch {
                folder: dir.path(),
                ..launch(identity, &options)
            };
            let args = arguments(&launch, None, None);
            let args = args.iter().filter_map(|arg| arg.to_str());
            let mut told = args.filter_map(|arg| arg.strip_prefix("--disable-features="));
            let first = told.next().unwrap();
            assert_eq!(told.next(), None, "the browser reads only one of them");
            #[cfg(target_os = "macos")]
            let of_system = COPY_OF_ITSELF;
            #[cfg(not(target_os = "macos"))]
            let of_system = NOTICES_OF_SYSTEM;
            let first = first.strip_suffix(of_system).unwrap();
            first.trim_end_matches(',').to_owned()
        };
        let network = dir.path().join("browser/Default/Network");
        std::fs::create_dir_all(&network).unwrap();
        let sessions = Connection::open(network.join("Device Bound Sessions")).unwrap();
        let table = "CREATE TABLE dbsc_session_tbl (key TEXT PRIMARY KEY, proto BLOB)";
        sessions.execute(table, []).unwrap();
        let unbound = "EnableBoundSessionCredentials,DeviceBoundSessions";
        let bound = "EnableBoundSessionCredentials";
        assert_eq!(without(&identity), unbound);
        // Nobody can tell while something holds the file.
        sessions.execute_batch("BEGIN EXCLUSIVE").unwrap();
        assert_eq!(without(&identity), bound);
        let one = "INSERT INTO dbsc_session_tbl VALUES ('https://a.example', x'01'); COMMIT";
        sessions.execute_batch(one).unwrap();
        assert_eq!(without(&identity), bound);
        identity.device = Some(device(DeviceKind::Android));
        assert_eq!(
            without(&identity),
            "EnableBoundSessionCredentials,EyeDropper,WebHID"
        );
    }

    #[test]
    fn a_way_without_datagrams_closes_the_doors_for_them() {
        let (identity, options) = (identity(Machine::ALIASMODE), LaunchOptions::default());
        let network = Network {
            port: 5,
            datagrams: false,
            exit: Some([198, 51, 100, 20].into()),
            closed_ports: vec![5, 6],
            onion: false,
            point: None,
            latency: None,
        };
        let launch = Launch {
            network: &network,
            ..launch(&identity, &options)
        };
        let args = arguments(&launch, None, None);
        for wanted in [
            "--proxy-server=socks5://127.0.0.1:5",
            "--fingerprint-webrtc-ip=198.51.100.20",
            "--fingerprint-webrtc-udp=block",
            "--disable-quic",
            "--aliasmode-closed-loopback-ports=5,6",
        ] {
            assert!(args.iter().any(|arg| arg == wanted), "no {wanted}");
        }
        assert_eq!(
            told(&launch, "webrtc.ip_handling_policy"),
            Some(json!("default"))
        );
        // Whatever the browser remembers of single sites.
        for shown in SHOWN_TO {
            assert_eq!(told(&launch, shown), Some(json!([])));
        }
    }

    #[test]
    fn a_call_is_told_the_address_of_a_proxy_that_keeps_it() {
        let mut identity = identity(Machine::ALIASMODE);
        let options = LaunchOptions::default();
        let address = "--fingerprint-webrtc-ip=198.51.100.20";
        let block = "--fingerprint-webrtc-udp=block";
        let exit = Some([198, 51, 100, 20].into());
        let (usual, mute) = ("default", "disable_non_proxied_udp");
        let (auto, connections) = (WebRtc::Auto, WebRtc::Connections);
        for (datagrams, onion, exit, webrtc, wanted, handling) in [
            (true, false, exit, auto, vec![address], usual),
            // Otherwise a page with the microphone would see the addresses of this computer.
            (true, false, None, auto, vec![block], mute),
            (false, false, exit, auto, vec![address, block], usual),
            (false, false, None, auto, vec![block], mute),
            (true, false, None, connections, vec![block], mute),
            (true, false, exit, connections, vec![address, block], usual),
            (false, true, None, auto, vec![block], mute),
        ] {
            identity.webrtc = webrtc;
            let network = Network {
                datagrams,
                exit,
                onion,
                ..crate::launch::tests::NETWORK.clone()
            };
            let launch = Launch {
                network: &network,
                ..launch(&identity, &options)
            };
            let args = arguments(&launch, None, None);
            let args = args.iter().filter_map(|arg| arg.to_str());
            let of_calls: Vec<_> = args.filter(|arg| arg.contains("webrtc")).collect();
            assert_eq!(of_calls, wanted, "{datagrams} {exit:?} {webrtc:?}");
            let policy = told(&launch, "webrtc.ip_handling_policy");
            assert_eq!(policy, Some(json!(handling)), "{datagrams} {exit:?}");
        }
    }

    #[test]
    fn the_start_is_as_the_person_set_it() {
        let options = LaunchOptions {
            window: Some(WindowSize {
                width: 1200,
                height: 800,
                x: -5,
                y: 10,
            }),
            startup: Startup::Pages(vec![StartPage::new("https://a.example/?q=1").unwrap()]),
            ..LaunchOptions::default()
        };
        let args = args(&options);
        assert_eq!(
            args[args.len() - 3..],
            [
                "--window-size=1200,800",
                "--window-position=-5,10",
                "https://a.example/?q=1"
            ]
        );
    }

    #[test]
    fn a_folder_with_a_comma_does_not_spoil_the_others() {
        let folders = ["ext/one", "a, b/ext/two", "ext/three"].map(PathBuf::from);
        let wanted = OsString::from("--load-extension=ext/one,ext/three");
        assert_eq!(extensions(&folders), Some(wanted));
        assert_eq!(extensions(&folders[1..2]), None);
        assert_eq!(extensions(&[]), None);
    }

    #[test]
    fn a_label_cannot_break_out_of_its_argument() {
        assert_eq!(label("a\"b\nc"), "abc \u{2014} ");
        assert_eq!(label(&"я".repeat(100)).chars().count(), LABEL_LENGTH + 3);
    }
}
