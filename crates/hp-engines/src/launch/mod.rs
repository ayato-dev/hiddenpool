//! Turns a profile into a program to start (02 §3): writes what the browser reads from its
//! folder and tells the arguments and the environment.

mod aliasmode;
mod camoucat;
mod files;

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hp_domain::identity::{Identity, Machine};
use hp_domain::profile::{LaunchOptions, Startup};
use hp_platform::process::SpawnSpec;

/// The way out of a browser: a port of this computer and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    /// Speaks `SOCKS5` on `127.0.0.1`.
    pub port: u16,
    /// Whether datagrams come back through it.
    pub datagrams: bool,
    /// The address sites see, when it is known.
    pub exit: Option<IpAddr>,
    /// Ports of this computer that pages must not notice.
    pub closed_ports: Vec<u16>,
    /// Whether sites inside Tor can be opened.
    pub onion: bool,
}

/// What a browser is started with.
#[derive(Debug, Clone, Copy)]
pub struct Launch<'a> {
    pub executable: &'a Path,
    /// The folder of the profile; everything the browser keeps goes below it.
    pub folder: &'a Path,
    pub identity: &'a Identity,
    pub options: &'a LaunchOptions,
    pub network: &'a Network,
    /// The name of the profile.
    pub label: &'a str,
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

    /// Writes the files of the browser and tells how to start it. The browser must not run.
    /// Works with the disk.
    pub fn prepare(&self) -> std::io::Result<SpawnSpec> {
        std::fs::create_dir_all(self.data())?;
        std::fs::create_dir_all(self.downloads())?;
        match &self.identity.machine {
            Machine::AliasMode => aliasmode::prepare(self),
            Machine::Camoucat { cores, fonts } => camoucat::prepare(self, *cores, fonts),
        }
    }

    /// A browser without a window after this long is not going to have one.
    #[must_use]
    pub fn patience(&self) -> Duration {
        match self.identity.machine {
            Machine::AliasMode => Duration::from_secs(45),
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
    use hp_domain::identity::{Geo, Geolocation, IdentitySeed, Os, OsFamily, ScreenSize};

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
            machine,
        }
    }

    pub static NETWORK: Network = Network {
        port: 40_123,
        datagrams: true,
        exit: None,
        closed_ports: Vec::new(),
        onion: false,
    };

    pub fn launch<'a>(identity: &'a Identity, options: &'a LaunchOptions) -> Launch<'a> {
        Launch {
            network: &NETWORK,
            executable: Path::new(r"C:\e\browser.exe"),
            folder: Path::new(r"C:\p"),
            identity,
            options,
            label: "Shop 1",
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
