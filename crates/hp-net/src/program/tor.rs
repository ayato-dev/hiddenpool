//! The settings of Tor (03 §5.7).

use std::iter::repeat_n;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use hp_domain::Secret;
use hp_domain::route::tor::{Bridges, Tor, bridges};
use hp_platform::os::for_old_programs;
use serde_json::Value;

use super::{Door, Ready, Start, Untold};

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

/// `folder`: where Tor keeps what it knows of the network, one for each route.
pub fn start(
    tor: &Tor,
    lines: &str,
    folder: &Path,
    program: &Path,
    door: &Door,
) -> Result<Start, Untold> {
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
    let is_dressed_up = |bridge: &&str| bridge.starts_with(|c: char| c.is_ascii_alphabetic());
    if bridges.iter().any(is_dressed_up) && !program.with_file_name(TRANSPORTS).is_file() {
        return Err(Untold::NoTransport);
    }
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
    let quoted = |path: PathBuf| {
        let text = path.to_string_lossy().replace('\\', "\\\\");
        for_old_programs(&text)
    };
    // From where the program works there may be a way without the letters it does not know, such
    // as those of the name of a person.
    let folder = quoted(folder.to_owned()).or_else(|| quoted(from_beside(program, folder)?));
    input.extend(folder.ok_or(Untold::Folder)?);
    input.extend(b"\"\n");
    Ok(Start {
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

/// The way to `folder` from the one the `program` is in. `None`: they are on different disks.
fn from_beside(program: &Path, folder: &Path) -> Option<PathBuf> {
    let mut around = program.ancestors().skip(1).enumerate();
    let (up, rest) =
        around.find_map(|(up, around)| Some((up, folder.strip_prefix(around).ok()?)))?;
    Some(repeat_n(Path::new(".."), up).chain([rest]).collect())
}

/// The bridges that come with the program.
fn known_bridges(program: &Path, kind: Bridges) -> io::Result<Vec<String>> {
    let file = program.with_file_name("pluggable_transports");
    let json = fs::read(file.join("pt_config.json"))?;
    let config: Value = serde_json::from_slice(&json)?;
    let name = if kind == Bridges::Snowflake {
        "snowflake"
    } else {
        "obfs4"
    };
    let lines = config["bridges"][name].as_array().into_iter().flatten();
    let lines: Vec<String> = lines
        .filter_map(|line| line.as_str().map(str::to_owned))
        .collect();
    if lines.is_empty() {
        return Err(io::Error::other(["there is no ", name].concat()));
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn door() -> Door {
        Door {
            port: 41950.try_into().unwrap(),
            login: String::new(),
            password: String::new(),
        }
    }

    /// With everything that comes with the program.
    fn settings(tor: &Tor, lines: &str) -> String {
        let installed = tempfile::tempdir().unwrap();
        let program = installed.path().join("tor.exe");
        let transports = program.with_file_name(TRANSPORTS);
        fs::create_dir_all(transports.parent().unwrap()).unwrap();
        fs::write(transports, "").unwrap();
        // Letters every Windows can tell Tor, whatever its language.
        let folder = Path::new(r"C:\Users\Ivan Petrov\tor");
        let start = start(tor, lines, folder, &program, &door()).unwrap();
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

    /// No Windows has all of these letters in the alphabet of its language.
    #[test]
    fn a_folder_is_told_whatever_the_name_of_the_person() {
        let data: PathBuf = [r"C:\Users", "Ünsal Жук 漢", "HiddenPool"].iter().collect();
        let program: PathBuf = ["engines", "tor", "16.0.4", "tor.exe"].iter().collect();
        let (program, folder) = (data.join(program), data.join("tor").join("route"));
        let beside: PathBuf = ["..", "..", "..", "tor", "route"].iter().collect();
        assert_eq!(from_beside(&program, &folder), Some(beside));
        if cfg!(windows) {
            assert_eq!(from_beside(&program, Path::new(r"D:\tor")), None);
        }
        start(&Tor::default(), "", &folder, &program, &door()).unwrap();
    }

    #[test]
    fn bridges_that_cannot_be_read_have_a_reason() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("tor.exe");
        let tor = Tor {
            country: None,
            bridges: Bridges::Snowflake,
        };
        let reason = || {
            let started = start(&tor, "", folder.path(), &program, &door());
            started.err().unwrap().to_string()
        };
        assert!(reason().starts_with("the bridges that come with it cannot be read: "));
        let transports = folder.path().join("pluggable_transports");
        fs::create_dir(&transports).unwrap();
        fs::write(transports.join("pt_config.json"), r#"{ "bridges": {} }"#).unwrap();
        assert!(reason().ends_with("there is no snowflake"));
    }

    /// Tor would only be silent: an antivirus likes to take that program away.
    #[test]
    fn bridges_need_the_program_that_speaks_to_them() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("tor.exe");
        let own = |lines| {
            let tor = Tor {
                country: None,
                bridges: Bridges::Own,
            };
            start(&tor, lines, folder.path(), &program, &door())
        };
        let needs = own("192.0.2.4:1 ABC\nobfs4 192.0.2.3:80 ABC cert=a");
        assert!(matches!(needs, Err(Untold::NoTransport)));
        assert!(own("192.0.2.4:1 ABC").is_ok());
        assert!(start(&Tor::default(), "", folder.path(), &program, &door()).is_ok());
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
