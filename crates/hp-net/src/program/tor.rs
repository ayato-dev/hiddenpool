//! The settings of Tor (03 §5.7).

use std::fs;
use std::path::Path;
use std::time::Duration;

use hp_domain::Secret;
use hp_domain::route::tor::{Bridges, Tor, bridges};
use hp_platform::os::for_old_programs;
use serde_json::Value;

use super::{Door, Ready, Start};

/// The last word of the program on its way into the network.
const IN: &str = "Bootstrapped 100%";
const COMES_IN: Duration = Duration::from_secs(120);
/// Volunteers have to be found first.
const COMES_IN_BY_BRIDGES: Duration = Duration::from_secs(240);
/// From the folder of the program, where it works: this setting cannot have a space.
const TRANSPORTS: &str = if cfg!(windows) {
    r"pluggable_transports\lyrebird.exe"
} else {
    "pluggable_transports/lyrebird"
};

/// `folder`: where Tor keeps what it knows of the network, one for each route. `None`: a
/// bridge or a folder cannot be told to the program.
pub fn start(tor: &Tor, lines: &str, folder: &Path, program: &Path, door: &Door) -> Option<Start> {
    let mut settings = format!(
        // Every login has circuits of its own, and they last as long as somebody uses them:
        // an address that jumps would throw a person out of their account. A slow site is
        // no reason for another circuit either, and neither is a faster one.
        "SocksPort 127.0.0.1:{} IsolateSOCKSAuth KeepAliveIsolateSOCKSAuth \
         NoIPv6Traffic\n\
         MaxCircuitDirtiness 86400\n\
         CircuitStreamTimeout 60\n\
         ConfluxEnabled 0\n\
         ClientOnly 1\n\
         AvoidDiskWrites 1\n\
         Log notice stdout\n\
         GeoIPFile ../data/geoip\n\
         GeoIPv6File ../data/geoip6\n",
        door.port
    );
    if let Some(country) = &tor.country {
        let country = country.to_ascii_lowercase();
        settings += &["ExitNodes {", &country, "}\nStrictNodes 1\n"].concat();
    }
    let known;
    let bridges: Vec<&str> = match tor.bridges {
        Bridges::None => Vec::new(),
        Bridges::Own => bridges(lines).collect(),
        Bridges::Snowflake | Bridges::Obfs4 => {
            known = known_bridges(program, tor.bridges)?;
            known.iter().map(String::as_str).collect()
        }
    };
    if tor.bridges != Bridges::None {
        settings += "UseBridges 1\nClientTransportPlugin obfs4,webtunnel,snowflake exec ";
        settings += TRANSPORTS;
        settings.push('\n');
        for bridge in bridges {
            settings += &["Bridge ", bridge, "\n"].concat();
        }
    }
    let mut input = settings.into_bytes();
    input.extend(b"DataDirectory \"");
    let folder = folder.to_string_lossy().replace('\\', "\\\\");
    input.extend(for_old_programs(&folder)?);
    input.extend(b"\"\n");
    Some(Start {
        // Nothing of another Tor on this computer.
        args: ["--defaults-torrc", "nothing", "-f", "-"]
            .map(Into::into)
            .into(),
        input: Secret::new(input),
        ready: Ready::Says {
            words: IN,
            within: if tor.bridges == Bridges::None {
                COMES_IN
            } else {
                COMES_IN_BY_BRIDGES
            },
        },
    })
}

/// The bridges that come with the program.
fn known_bridges(program: &Path, kind: Bridges) -> Option<Vec<String>> {
    let file = program.with_file_name("pluggable_transports");
    let json = fs::read(file.join("pt_config.json")).ok()?;
    let config: Value = serde_json::from_slice(&json).ok()?;
    let name = if kind == Bridges::Snowflake {
        "snowflake"
    } else {
        "obfs4"
    };
    let lines = config["bridges"][name].as_array()?.iter();
    let lines: Vec<String> = lines
        .filter_map(|line| line.as_str().map(str::to_owned))
        .collect();
    (!lines.is_empty()).then_some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(tor: &Tor, lines: &str) -> String {
        let door = Door {
            port: 41950.try_into().unwrap(),
            login: String::new(),
            password: String::new(),
        };
        // Letters every Windows can tell Tor, whatever its language.
        let folder = Path::new(r"C:\Users\Ivan Petrov\tor");
        let start = start(tor, lines, folder, Path::new("tor.exe"), &door).unwrap();
        String::from_utf8_lossy(start.input.expose()).into_owned()
    }

    #[test]
    fn only_this_computer_is_let_in_and_each_login_apart() {
        let plain = settings(&Tor::default(), "");
        let first = plain.lines().next().unwrap();
        assert!(first.starts_with("SocksPort 127.0.0.1:41950 IsolateSOCKSAuth"));
        assert!(
            !plain.contains("ExitNodes") && !plain.contains("Bridge"),
            "{plain}"
        );
        assert!(plain.ends_with("\\\\tor\"\n"), "{plain}");
    }

    #[test]
    fn a_country_and_bridges_are_told() {
        let tor = Tor {
            country: Some("DE".into()),
            bridges: Bridges::Own,
        };
        let told = settings(
            &tor,
            "Bridge obfs4 192.0.2.3:80 ABC cert=a\n\n192.0.2.4:1 ABC",
        );
        for wanted in [
            "ExitNodes {de}\nStrictNodes 1\n",
            "UseBridges 1\n",
            "Bridge obfs4 192.0.2.3:80 ABC cert=a\nBridge 192.0.2.4:1 ABC\n",
        ] {
            assert!(told.contains(wanted), "{told}");
        }
    }
}
