//! Turns a profile into a program to start (02 §3): writes what the browser reads from its
//! folder and tells the arguments and the environment.

mod aliasmode;
mod camoucat;
pub(crate) mod files;

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hp_domain::identity::{
    DeviceKind, Geolocation, Gpu, Identity, IdentitySeed, Machine, Monitor, OsFamily, PhoneView,
    ScreenSize, WebRtc, user_agent,
};
use hp_domain::profile::{EngineId, LaunchOptions, Startup, WindowSize};
use hp_domain::route::Point;
use hp_platform::process::SpawnSpec;

/// The way out of a browser: a port of this computer and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    /// Speaks `SOCKS5` on `127.0.0.1`.
    pub port: u16,
    /// Whether datagrams come back through it.
    pub datagrams: bool,
    /// The address sites see, when it stays the same. A call shows it.
    pub exit: Option<IpAddr>,
    /// Ports of this computer that pages must not notice.
    pub closed_ports: Vec<u16>,
    /// Whether sites inside Tor can be opened.
    pub onion: bool,
    /// Where the exit is, for a site that may ask about it.
    pub point: Option<Point>,
    /// How long a new connection took to answer, in milliseconds, when it was checked.
    pub latency: Option<u32>,
}

/// The task bar of Windows 11 and that of Windows 10, in CSS pixels.
const TASK_BAR: u32 = 48;
const TASK_BAR_10: u32 = 40;
/// The menu bar of a Mac, in CSS pixels, since macOS 26 and before, and the same around a notch in the
/// screen.
const MENU_BAR: u32 = 31;
const MENU_BAR_15: u32 = 25;
const NOTCH_BAR: u32 = 33;
const NOTCH_BAR_15: u32 = 38;
const NOTCHED: [(u32, u32); 5] = [
    (1470, 956),
    (1512, 982),
    (1710, 1107),
    (1710, 1112),
    (1728, 1117),
];
/// The Dock of a Mac nobody has changed, and how much more it takes on some.
const DOCK: u32 = 78;
const DOCKS: usize = 9;
/// What Camoucat takes for the Dock of a Mac. Its menu bar is that of an older system.
const DOCK_OF_CAMOUCAT: u32 = 51;
/// The bar at the top of a desktop with Ubuntu.
const TOP_BAR: u32 = 32;
/// What Android and its Chrome keep of the screen for themselves, in CSS pixels.
const PHONE_BARS: u32 = 132;
/// The narrowest page a window of Chromium can have, and what is around it.
const NARROWEST: u32 = 500;
const WINDOW_SIDES: u32 = 16;
const WINDOW_BARS: u32 = 96;

/// Who works with a browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hands {
    /// A person, in its window.
    Person,
    /// A person and agents: the browser listens to a channel too
    /// (`hp_platform::process::Channel`).
    Both,
    /// Only we, through a channel. Nobody sees its window.
    Ours,
}

impl Hands {
    #[must_use]
    pub fn has_channel(self) -> bool {
        self != Self::Person
    }
}

/// What a browser is started with.
#[derive(Debug, Clone, Copy)]
pub struct Launch<'a> {
    pub executable: &'a Path,
    /// Of the browser itself: `159.0.8154.34`.
    pub version: &'a str,
    /// The folder of the profile; everything the browser keeps goes below it.
    pub folder: &'a Path,
    pub identity: &'a Identity,
    pub options: &'a LaunchOptions,
    pub network: &'a Network,
    /// The real one.
    pub monitor: Option<Monitor>,
    /// The name of the profile.
    pub label: &'a str,
    pub hands: Hands,
    /// Its window must not come before the eyes of the person.
    pub is_unseen: bool,
    /// Folders of extensions, for the browsers that have to be told.
    pub extensions: &'a [PathBuf],
    /// What the seed draws for a purpose, out of so many.
    pub chance: fn(&IdentitySeed, &str, usize) -> usize,
}

impl Launch<'_> {
    /// Where the browser keeps its data.
    fn data(&self) -> PathBuf {
        self.folder.join("browser")
    }

    fn downloads(&self) -> PathBuf {
        self.folder.join("downloads")
    }

    fn pages(&self) -> impl Iterator<Item = &str> {
        let pages = match &self.options.startup {
            Startup::Pages(pages) => pages.as_slice(),
            Startup::NewTab | Startup::RestoreLast => &[],
        };
        pages.iter().map(hp_domain::profile::StartPage::as_str)
    }

    /// The screen, when it is not simply the monitor.
    fn other_screen(&self) -> Option<ScreenSize> {
        let wanted = self.identity.screen?;
        let real = self.monitor.map(Monitor::css_size);
        let is_other = Some(wanted) != real || self.identity.device.is_some();
        is_other.then_some(wanted)
    }

    /// What the system keeps of the screen at its top and at its bottom, in CSS pixels.
    fn bars(&self) -> (u32, u32) {
        if let Machine::Camoucat { .. } = self.identity.machine {
            // It follows only the system, and passes over whatever else it is told.
            return match self.identity.os.family {
                OsFamily::Windows => (0, TASK_BAR),
                OsFamily::Macos => (MENU_BAR_15, DOCK_OF_CAMOUCAT),
                OsFamily::Linux | OsFamily::Android | OsFamily::Ios => (0, 0),
            };
        }
        let task_bar = if self.identity.os.version == "10" {
            TASK_BAR_10
        } else {
            TASK_BAR
        };
        match self.identity.kind() {
            DeviceKind::This if cfg!(windows) => (0, task_bar),
            DeviceKind::Windows => (0, task_bar),
            DeviceKind::This | DeviceKind::Mac => {
                let screen = self.identity.screen;
                let size = screen.map(|screen| (screen.width, screen.height));
                let has_notch = size.is_some_and(|size| NOTCHED.contains(&size));
                let version = self.identity.os.version.split('.').next();
                let version = version.and_then(|version| version.parse::<u16>().ok());
                let is_new = version.is_some_and(|version| version >= 26);
                let menu = match (has_notch, is_new) {
                    (false, false) => MENU_BAR_15,
                    (false, true) => MENU_BAR,
                    (true, false) => NOTCH_BAR_15,
                    (true, true) => NOTCH_BAR,
                };
                let more = (self.chance)(&self.identity.seed, "dock", DOCKS);
                (menu, DOCK + u32::try_from(more).unwrap_or_default())
            }
            DeviceKind::Linux => (TOP_BAR, 0),
            DeviceKind::Android | DeviceKind::Iphone => (0, 0),
        }
    }

    /// How the pages of a phone lie in their window. They have to be put there through the
    /// channel, and so have the first of them: before that a page would see a computer.
    #[must_use]
    pub fn phone(&self) -> Option<PhoneView> {
        let device = self.identity.device.as_ref()?;
        let screen = self.identity.screen?;
        if !device.kind.is_phone() {
            return None;
        }
        let page = ScreenSize {
            width: screen.width,
            height: screen.height.saturating_sub(PHONE_BARS),
        };
        let monitor = self.monitor.map(Monitor::css_size);
        let height = monitor.map_or(1080, |monitor| monitor.height);
        let room = height.saturating_sub(TASK_BAR + WINDOW_BARS);
        // As large as the window allows: the letters of a phone are small.
        let zoom = (NARROWEST * 100 / page.width.max(1)).min(room * 100 / page.height.max(1));
        Some(PhoneView {
            page,
            screen,
            density: device.density,
            zoom: u16::try_from(zoom.max(50)).unwrap_or(100),
            iphone: (device.kind == DeviceKind::Iphone).then(|| {
                let own = self.identity.user_agent.as_deref();
                user_agent(own, &self.identity.os, &EngineId::ALIASMODE, self.version)
            }),
        })
    }

    /// Whether the browser listens to a channel. A phone needs one for its screen.
    #[must_use]
    pub fn has_channel(&self) -> bool {
        self.hands.has_channel() || self.phone().is_some()
    }

    /// The pages to open through the channel.
    #[must_use]
    pub fn pages_of_phone(&self) -> Vec<String> {
        self.pages().map(str::to_owned).collect()
    }

    /// A window that would not fit the screen of the fingerprint would give it away.
    fn window(&self) -> Option<WindowSize> {
        if let Some(phone) = self.phone() {
            let place = self.options.window;
            return Some(WindowSize {
                width: NARROWEST + WINDOW_SIDES,
                height: phone.page.height * u32::from(phone.zoom) / 100 + WINDOW_BARS,
                x: place.map_or(0, |place| place.x),
                y: place.map_or(0, |place| place.y),
            });
        }
        let screen = self.other_screen();
        let (top, below) = self.bars();
        // The bar of this computer would lie over the end of a higher one.
        let real = self.monitor.map(|monitor| monitor.css_size().height);
        let room = real.map_or(u32::MAX, |real| real.saturating_sub(top + TASK_BAR));
        let whole = screen.map(|screen| WindowSize {
            width: screen.width,
            height: screen.height.saturating_sub(top + below).min(room),
            x: 0,
            y: i32::try_from(top).unwrap_or_default(),
        });
        match (self.options.window, whole) {
            (Some(own), Some(whole)) if own.width > whole.width || own.height > whole.height => {
                Some(whole)
            }
            (own, whole) => own.or(whole),
        }
    }

    /// Whether datagrams may be used: the proxy carries them, and the person has nothing
    /// against it.
    fn has_datagrams(&self) -> bool {
        self.network.datagrams && self.identity.webrtc == WebRtc::Auto
    }

    /// What a site hears when it asks where the person is. `None`: it is refused.
    fn point(&self) -> Option<Point> {
        match self.identity.geolocation(OsFamily::HERE) {
            Geolocation::Blocked => None,
            Geolocation::Exit => self.network.point,
            Geolocation::At(point) => Some(point),
        }
    }

    /// How exact that place is, in metres: as computers find it by the networks around them.
    fn accuracy(&self) -> u16 {
        /// From 30 to 150.
        const CHOICES: usize = 121;
        let drawn = (self.chance)(&self.identity.seed, "accuracy", CHOICES);
        30 + u16::try_from(drawn).unwrap_or_default()
    }

    /// Writes the files of the browser and tells how to start it. The browser must not run.
    /// Works with the disk.
    pub fn prepare(&self) -> std::io::Result<SpawnSpec> {
        std::fs::create_dir_all(self.data())?;
        std::fs::create_dir_all(self.downloads())?;
        match &self.identity.machine {
            Machine::AliasMode { cores, memory, .. } => aliasmode::prepare(self, *cores, *memory),
            Machine::Camoucat { cores, fonts } => camoucat::prepare(self, *cores, fonts),
        }
    }

    /// A browser without a window after this long is not going to have one.
    #[must_use]
    pub fn patience(&self) -> Duration {
        match self.identity.machine {
            Machine::AliasMode { .. } => Duration::from_secs(45),
            // Reads fonts and builds its caches at the first start.
            Machine::Camoucat { .. } => Duration::from_secs(90),
        }
    }
}

/// Why the browser refused to start, if this line of its output says so. Meaningful only until
/// its window is there: later a page may print anything.
#[must_use]
pub fn refusal(line: &str) -> Option<&str> {
    if let Some((_, reason)) = line.split_once("apostate: ") {
        return Some(reason.trim());
    }
    let markers = [
        "CAMOU_PREFS could not be applied",
        "Invalid JSON passed to CAMOU_CONFIG",
    ];
    markers
        .iter()
        .any(|marker| line.contains(marker))
        .then(|| line.trim())
}

/// Every other Mac has a processor of Intel.
fn has_chip_of_apple(gpu: &Gpu) -> bool {
    gpu.name().starts_with("Apple")
}

/// Variables that would change a browser behind our back. The names are in capitals.
fn is_unwanted(name: &str) -> bool {
    const PREFIXES: [&str; 5] = ["CAMOU", "MOZ_", "PW_PIPE_", "HIDDENPOOL_", "RUST_"];
    const NAMES: [&str; 5] = [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "CHROME_LOG_FILE",
    ];
    PREFIXES.iter().any(|prefix| name.starts_with(prefix)) || NAMES.contains(&name)
}

#[cfg(test)]
mod tests {
    use hp_domain::identity::{Device, Geo, Os};

    use super::*;

    pub fn identity(machine: Machine) -> Identity {
        Identity {
            seed: IdentitySeed::from_bytes([7; 16]),
            data_version: "test".to_owned(),
            created_at: 0,
            os: Os {
                family: OsFamily::Windows,
                version: "11".to_owned(),
            },
            screen: Some(ScreenSize {
                width: 1920,
                height: 1080,
            }),
            geo: Some(Geo {
                languages: vec!["de-DE".to_owned(), "de".to_owned()],
                time_zone: "Europe/Berlin".to_owned(),
                geolocation: Geolocation::Blocked,
            }),
            has_own_place: false,
            webrtc: WebRtc::Auto,
            machine,
            device: None,
            user_agent: None,
            noise: false,
        }
    }

    pub static NETWORK: Network = Network {
        port: 40_123,
        datagrams: true,
        exit: None,
        closed_ports: Vec::new(),
        onion: false,
        point: None,
        latency: None,
    };

    /// One that shows as much as this screen.
    pub fn monitor(screen: ScreenSize) -> Monitor {
        Monitor {
            width: screen.width,
            height: screen.height,
            scale_percent: 100,
        }
    }

    pub fn launch<'a>(identity: &'a Identity, options: &'a LaunchOptions) -> Launch<'a> {
        Launch {
            network: &NETWORK,
            monitor: identity.screen.map(monitor),
            executable: Path::new(r"C:\e\browser.exe"),
            version: "159.0.8154.34",
            folder: Path::new(r"C:\p"),
            identity,
            options,
            label: "Shop 1",
            hands: Hands::Person,
            is_unseen: false,
            extensions: &[],
            chance: |_, _, count| count / 2,
        }
    }

    #[test]
    fn a_window_leaves_room_for_the_task_bar_of_its_windows() {
        let mut identity = identity(Machine::ALIASMODE);
        let gpu = Gpu {
            vendor: String::new(),
            renderer: String::new(),
        };
        identity.device = Some(Device {
            kind: DeviceKind::Windows,
            model: String::new(),
            gpu,
            density: 10_000,
            battery: None,
            cameras: 0,
            microphones: 0,
        });
        let options = LaunchOptions::default();
        let window = |identity: &Identity, height| {
            let monitor = monitor(ScreenSize {
                width: 2560,
                height,
            });
            let launch = Launch {
                monitor: Some(monitor),
                ..launch(identity, &options)
            };
            let window = launch.window().unwrap();
            (window.y, window.height)
        };
        for (version, height) in [("11", 1032), ("10", 1040)] {
            version.clone_into(&mut identity.os.version);
            assert_eq!(window(&identity, 1440), (0, height), "{version}");
            // That of this computer takes its room as well.
            assert_eq!(window(&identity, 1080), (0, 1032), "{version}");
        }
        // Pages of Camoucat see what it takes off by itself.
        identity.machine = Machine::Camoucat {
            cores: 8,
            fonts: Vec::new(),
        };
        for (family, y, height) in [
            (OsFamily::Windows, 0, 1032),
            (OsFamily::Macos, 25, 1004),
            (OsFamily::Linux, 0, 1080),
        ] {
            identity.os.family = family;
            assert_eq!(window(&identity, 1440), (y, height), "{family:?}");
        }
    }

    #[test]
    fn a_mac_has_the_menu_bar_of_its_system_and_a_dock() {
        let mut identity = identity(Machine::ALIASMODE);
        identity.os.family = OsFamily::Macos;
        identity.device = Some(Device {
            kind: DeviceKind::Mac,
            model: "pro-16-m4-max".to_owned(),
            gpu: Gpu {
                vendor: String::new(),
                renderer: String::new(),
            },
            density: 20_000,
            battery: None,
            cameras: 1,
            microphones: 1,
        });
        let options = LaunchOptions::default();
        for (version, width, height, top) in [
            ("26.7.4", 1728, 1117, 33),
            ("15.8.4", 1728, 1117, 38),
            ("27.3", 1920, 1080, 31),
            ("14.8.8", 1920, 1080, 25),
        ] {
            version.clone_into(&mut identity.os.version);
            identity.screen = Some(ScreenSize { width, height });
            let window = launch(&identity, &options).window().unwrap();
            let free = height - u32::try_from(top).unwrap() - 82;
            assert_eq!((window.y, window.height), (top, free), "{version}");
        }
    }

    #[test]
    fn a_refusal_is_found_in_the_output() {
        assert_eq!(
            refusal("[1:2:ERROR] apostate: --fingerprint-x=512 is above 24"),
            Some("--fingerprint-x=512 is above 24")
        );
        assert!(refusal("Error: CAMOU_PREFS could not be applied (a.b): x").is_some());
        assert_eq!(refusal("*** You are running in headless mode."), None);
    }
}
