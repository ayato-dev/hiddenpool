//! Tor: a way through three strangers, with the address of the last of them (03 §5.7).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const MOST_BRIDGES: usize = 20;
const LONGEST_BRIDGE: usize = 1024;
/// The ways to dress Tor up that the program can do.
const TRANSPORTS: [&str; 3] = ["obfs4", "webtunnel", "snowflake"];
const FINGERPRINT: usize = 40;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Tor {
    /// Where to come out, as two letters: `DE`. Without it Tor chooses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    #[serde(default)]
    pub bridges: Bridges,
}

/// Ways into Tor where it is closed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Bridges {
    #[default]
    None,
    /// Through the browsers of volunteers.
    Snowflake,
    /// The ones that come with Tor.
    Obfs4,
    /// The person has got them somewhere. They are a secret.
    Own,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, thiserror::Error,
)]
#[serde(rename_all = "snake_case")]
pub enum TorProblem {
    #[error("a country is two letters")]
    Country,
    #[error("a line is not a bridge of Tor")]
    Bridge,
    #[error("there are no bridges")]
    NoBridges,
}

impl Tor {
    /// Whether Tor may be told the settings.
    pub fn check_settings(&self) -> Result<(), TorProblem> {
        let is_code =
            |code: &String| code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase());
        let is_good = self.country.as_ref().is_none_or(is_code);
        is_good.then_some(()).ok_or(TorProblem::Country)
    }

    /// The same, and whether it may be told the `lines`: the bridges of the person, one a line.
    pub fn check(&self, lines: &str) -> Result<(), TorProblem> {
        self.check_settings()?;
        if self.bridges != Bridges::Own {
            return Ok(());
        }
        let bridges: Vec<_> = bridges(lines).collect();
        if bridges.is_empty() {
            return Err(TorProblem::NoBridges);
        }
        let fits = bridges.len() <= MOST_BRIDGES && bridges.into_iter().all(is_bridge);
        fits.then_some(()).ok_or(TorProblem::Bridge)
    }
}

/// The lines without the word `Bridge` some of them begin with.
pub fn bridges(lines: &str) -> impl Iterator<Item = &str> {
    let lines = lines.lines().map(str::trim);
    let lines = lines.map(|line| line.strip_prefix("Bridge ").unwrap_or(line).trim());
    lines.filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// `[transport] address:port fingerprint [key=value ...]`.
fn is_bridge(line: &str) -> bool {
    let mut words = line.split(' ').filter(|word| !word.is_empty()).peekable();
    let transport = words.next_if(|word| word.starts_with(|c: char| c.is_ascii_alphabetic()));
    let address = words.next().unwrap_or_default();
    let port = address
        .rsplit_once(':')
        .map(|(_, port)| port.parse::<u16>());
    let print = words.next().unwrap_or_default();
    let is_print = print.len() == FINGERPRINT && print.bytes().all(|b| b.is_ascii_hexdigit());
    line.len() <= LONGEST_BRIDGE
        && !line.contains(|c: char| c.is_control() || c == '"' || c == '\\')
        && transport.is_none_or(|name| TRANSPORTS.contains(&name))
        && matches!(port, Some(Ok(1..)))
        && is_print
        && words.all(|word| word.contains('='))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRINT: &str = "2B280B23E1107BB62ABFC40DDCC8824814F80A72";

    #[test]
    fn bridges_are_looked_at_before_tor_sees_them() {
        let own = Tor {
            country: Some("DE".into()),
            bridges: Bridges::Own,
        };
        let good = format!(
            "Bridge obfs4 192.0.2.3:80 {PRINT} cert=abc/+ iat-mode=0\n\n\
             webtunnel [2001:db8::1]:443 {PRINT} url=https://a.example/x ver=0.0.1\n 192.0.2.4:9001 {PRINT}"
        );
        assert_eq!(own.check(&good), Ok(()));
        assert_eq!(bridges(&good).count(), 3);
        assert_eq!(own.check(" \n# none"), Err(TorProblem::NoBridges));
        for bad in [
            format!("meek_lite 192.0.2.3:80 {PRINT} url=a"),
            format!("obfs4 192.0.2.3 {PRINT} cert=a"),
            "obfs4 192.0.2.3:80 cert=a".to_owned(),
            format!("192.0.2.3:80 {PRINT}\tSocksPort 1"),
            format!("192.0.2.3:80 {PRINT} SocksPort"),
        ] {
            assert_eq!(own.check(&bad), Err(TorProblem::Bridge), "{bad}");
        }
        let country = |code: &str| Tor {
            country: Some(code.into()),
            bridges: Bridges::None,
        };
        assert_eq!(country("NL").check(""), Ok(()));
        for bad in ["nl", "NLD", "{}"] {
            assert_eq!(country(bad).check(""), Err(TorProblem::Country));
        }
    }
}
