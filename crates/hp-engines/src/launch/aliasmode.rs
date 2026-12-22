//! `AliasMode` (02 §6): the fingerprint goes into the arguments.

use std::ffi::OsString;
use std::io;

use hp_domain::identity::OsFamily;
use hp_domain::profile::Startup;
use hp_platform::process::{SpawnSpec, environment_without};
use serde_json::{Value, json};

use super::{Launch, files, is_unwanted};

/// The browser refuses a site without asking.
const BLOCK: u8 = 2;
const LABEL_LENGTH: usize = 64;

pub fn prepare(launch: &Launch<'_>) -> io::Result<SpawnSpec> {
    let data = launch.data();
    std::fs::create_dir_all(data.join("Default"))?;
    files::patch_json(
        &data.join("Default").join("Preferences"),
        &preferences(launch),
    )?;
    // An extension must not keep the browser alive after its last window.
    let state = [("background_mode.enabled", json!(false))];
    files::patch_json(&data.join("Local State"), &state)?;
    Ok(SpawnSpec {
        program: launch.executable.to_path_buf(),
        args: arguments(launch),
        env: environment_without(is_unwanted),
    })
}

fn preferences(launch: &Launch<'_>) -> Vec<(&'static str, Value)> {
    let downloads = json!(launch.downloads());
    let mut values = vec![
        // Without these two the browser complains after every forced end.
        ("profile.exit_type", json!("Normal")),
        ("profile.exited_cleanly", json!(true)),
        ("download.default_directory", downloads.clone()),
        ("savefile.default_directory", downloads),
        (
            "profile.default_content_setting_values.geolocation",
            json!(BLOCK),
        ),
    ];
    let handling = if launch.network.datagrams {
        "default_public_interface_only"
    } else {
        "disable_non_proxied_udp"
    };
    values.push(("webrtc.ip_handling_policy", json!(handling)));
    if let Some(geo) = &launch.identity.geo {
        values.push(("intl.accept_languages", json!(geo.languages.join(","))));
    }
    values
}

fn arguments(launch: &Launch<'_>) -> Vec<OsString> {
    let identity = launch.identity;
    let platform = match identity.os.family {
        OsFamily::Windows => "windows",
        OsFamily::Macos => "macos",
        OsFamily::Linux => "linux",
    };
    let mut data = OsString::from("--user-data-dir=");
    data.push(launch.data());
    let mut args = vec![data];
    let mut add = |arg: String| args.push(arg.into());
    add("--no-first-run".to_owned());
    add("--no-default-browser-check".to_owned());
    add(format!("--fingerprint={}", identity.seed.to_hex()));
    add(format!("--fingerprint-platform={platform}"));
    // The real graphics card: a page can measure it.
    add("--fingerprint-gpu-host".to_owned());
    if let Some(screen) = identity.screen {
        add(format!("--fingerprint-screen-width={}", screen.width));
        add(format!("--fingerprint-screen-height={}", screen.height));
    }
    if let Some(geo) = &identity.geo {
        add(format!("--fingerprint-locale={}", geo.languages.join(",")));
        add(format!("--fingerprint-timezone={}", geo.time_zone));
    }
    let network = launch.network;
    // One proxy and no way around it: `<-loopback>` takes back even the exception for this
    // computer.
    add(format!(
        "--proxy-server=socks5://127.0.0.1:{}",
        network.port
    ));
    add("--proxy-bypass-list=<-loopback>".to_owned());
    if let Some(exit) = network.exit {
        add(format!("--fingerprint-webrtc-ip={exit}"));
    }
    if !network.datagrams {
        add("--fingerprint-webrtc-udp=block".to_owned());
        add("--disable-quic".to_owned());
    }
    if !network.closed_ports.is_empty() {
        let ports: Vec<_> = network.closed_ports.iter().map(u16::to_string).collect();
        add(format!(
            "--aliasmode-closed-loopback-ports={}",
            ports.join(",")
        ));
    }
    add(format!("--aliasmode-window-label={}", label(launch.label)));
    if let Some(window) = launch.options.window {
        add(format!("--window-size={},{}", window.width, window.height));
        add(format!("--window-position={},{}", window.x, window.y));
    }
    if launch.options.startup == Startup::RestoreLast {
        add("--restore-last-session".to_owned());
    }
    args.extend(launch.pages().map(OsString::from));
    args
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
    use hp_domain::identity::Machine;
    use hp_domain::profile::{LaunchOptions, StartPage, WindowSize};

    fn args(options: &LaunchOptions) -> Vec<String> {
        let identity = identity(Machine::AliasMode);
        arguments(&launch(&identity, options))
            .into_iter()
            .map(|arg| arg.into_string().unwrap())
            .collect()
    }

    #[test]
    fn the_fingerprint_goes_into_the_arguments() {
        assert_eq!(
            args(&LaunchOptions::default()),
            [
                r"--user-data-dir=C:\p\browser",
                "--no-first-run",
                "--no-default-browser-check",
                "--fingerprint=07070707070707070707070707070707",
                "--fingerprint-platform=windows",
                "--fingerprint-gpu-host",
                "--fingerprint-screen-width=1920",
                "--fingerprint-screen-height=1080",
                "--fingerprint-locale=de-DE,de",
                "--fingerprint-timezone=Europe/Berlin",
                "--proxy-server=socks5://127.0.0.1:40123",
                "--proxy-bypass-list=<-loopback>",
                "--aliasmode-window-label=Shop 1 \u{2014} ",
            ]
        );
    }

    #[test]
    fn a_way_without_datagrams_closes_the_doors_for_them() {
        let (identity, options) = (identity(Machine::AliasMode), LaunchOptions::default());
        let network = Network {
            port: 5,
            datagrams: false,
            exit: Some([198, 51, 100, 20].into()),
            closed_ports: vec![5, 6],
            onion: false,
        };
        let launch = Launch {
            network: &network,
            ..launch(&identity, &options)
        };
        let args = arguments(&launch);
        for wanted in [
            "--proxy-server=socks5://127.0.0.1:5",
            "--fingerprint-webrtc-ip=198.51.100.20",
            "--fingerprint-webrtc-udp=block",
            "--disable-quic",
            "--aliasmode-closed-loopback-ports=5,6",
        ] {
            assert!(args.iter().any(|arg| arg == wanted), "no {wanted}");
        }
        let policy = (
            "webrtc.ip_handling_policy",
            json!("disable_non_proxied_udp"),
        );
        assert!(preferences(&launch).contains(&policy));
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
    fn a_label_cannot_break_out_of_its_argument() {
        assert_eq!(label("a\"b\nc"), "abc \u{2014} ");
        assert_eq!(label(&"я".repeat(100)).chars().count(), LABEL_LENGTH + 3);
    }
}
