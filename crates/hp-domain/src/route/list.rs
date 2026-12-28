//! Lists of proxies as people get them from providers: one a line, in several forms
//! (03 §9.2, §9.3).

use std::borrow::Cow;
use std::num::NonZeroU16;

use base64::Engine as _;
use base64::alphabet::{STANDARD, URL_SAFE};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::xray::ServerProblem;
use super::xray::link::{Params, carrier_problem, cover_of_bare};
use super::{Cipher, ConfProblem, Password, Protocol, Proxy, ProxyProblem, Way, config, xray};
use crate::host::Host;

/// A proxy from a list, not saved yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListedProxy {
    /// From the `#name` at the end of a link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(flatten)]
    pub proxy: Proxy,
    #[serde(default)]
    pub password: Password,
}

/// Something else to save: a server of Xray or a VPN.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: Option<String>,
    pub way: Way,
    pub password: Password,
}

impl From<ListedProxy> for Listed {
    fn from(listed: ListedProxy) -> Self {
        Self {
            name: listed.name,
            way: Way::Proxy(listed.proxy),
            password: listed.password,
        }
    }
}

/// One line of a list as it was understood.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Proxy(ListedProxy),
    Other(Listed),
    /// `1.1.1.1:80:2.2.2.2:90`: either half may be the address. `address_first` is
    /// `host:port:login:password`.
    Unclear {
        address_first: ListedProxy,
        login_first: ListedProxy,
    },
    Bad(LineProblem),
}

/// Why a line is not a proxy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "problem", rename_all = "snake_case")]
pub enum LineProblem {
    /// Not a form we know.
    Form,
    Host {
        text: String,
    },
    Port {
        text: String,
    },
    /// A link of a kind this version does not know.
    Scheme {
        scheme: String,
    },
    /// A cipher that is not safe any more, or unknown.
    Cipher {
        name: String,
    },
    /// `Shadowsocks` with a plugin.
    Plugin,
    Proxy {
        reason: ProxyProblem,
    },
    /// The entry of a `WireGuard` or `AmneziaWG` tunnel.
    Tunnel {
        reason: ConfProblem,
    },
    /// The talk with a server goes inside something this program does not know.
    Carrier {
        name: String,
    },
    /// The file reaches the server through another one, and straight it would see the address of
    /// this computer.
    Behind {
        name: String,
    },
    Server {
        reason: ServerProblem,
    },
}

impl LineProblem {
    /// Whether there is a server in the line, and this version cannot use it. The rest may be any
    /// text at all.
    #[must_use]
    pub fn is_about_a_server(&self) -> bool {
        !matches!(self, Self::Form | Self::Host { .. } | Self::Port { .. })
    }
}

impl From<ServerProblem> for LineProblem {
    fn from(reason: ServerProblem) -> Self {
        Self::Server { reason }
    }
}

impl From<ProxyProblem> for LineProblem {
    fn from(reason: ProxyProblem) -> Self {
        Self::Proxy { reason }
    }
}

/// Every line that is not empty and not a comment, with its number from one. `kind` is the
/// protocol of the lines that do not name one.
pub fn parse_list<'a>(
    text: &'a str,
    kind: &'a Protocol,
) -> impl Iterator<Item = (usize, Line)> + 'a {
    let lines = text.lines().enumerate();
    lines.filter_map(move |(index, line)| {
        let line = line.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
        let is_proxy = !line.is_empty() && !line.starts_with('#');
        is_proxy.then(|| (index + 1, parse_line(line, kind)))
    })
}

#[must_use]
pub fn parse_line(line: &str, kind: &Protocol) -> Line {
    let line = line.trim();
    let parsed = match line.split_once("://") {
        Some((scheme, rest)) if is_scheme(scheme) => {
            let scheme = scheme.to_ascii_lowercase();
            if scheme == "vpn" {
                return config::amnezia(rest).map_or_else(Line::Bad, Line::Other);
            }
            match xray::link::read(&scheme, rest) {
                Some(server) => server.map(Line::Other),
                None => from_link(&scheme, rest).map(Line::Proxy),
            }
        }
        _ => plain(line, kind),
    };
    parsed.unwrap_or_else(Line::Bad)
}

/// Whether a link can begin so. In a page of the web and in a password anything may stand there.
fn is_scheme(text: &str) -> bool {
    let is_part = |byte: u8| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte);
    text.starts_with(|first: char| first.is_ascii_alphabetic()) && text.bytes().all(is_part)
}

fn from_link(scheme: &str, rest: &str) -> Result<ListedProxy, LineProblem> {
    let protocol = match scheme {
        "http" => Protocol::Http,
        "https" => Protocol::Https {
            server_name: None,
            insecure: false,
        },
        "socks4" | "socks4a" => Protocol::Socks4,
        "socks5" | "socks5h" | "socks" => Protocol::Socks5,
        "ss" => return shadowsocks(rest),
        other => {
            return Err(LineProblem::Scheme {
                scheme: other.chars().take(20).collect(),
            });
        }
    };
    let (rest, name) = without_name(rest);
    // This is what v2rayN calls them, and it writes them like those of `Shadowsocks`.
    let hidden = (scheme == "socks").then(|| hidden(main_of(rest))).flatten();
    let mut listed = if let Some((user, address)) = hidden {
        let (login, password) = user.split_once(':').unwrap_or((&user, ""));
        proxy(&address, login, password, &protocol)?
    } else {
        let rest = rest.split(['/', '?']).next().unwrap_or(rest);
        let (user, address) = rest.rsplit_once('@').unwrap_or(("", rest));
        let (login, password) = user.split_once(':').unwrap_or((user, ""));
        proxy(address, &decoded(login), &decoded(password), &protocol)?
    };
    listed.name = name;
    Ok(listed)
}

/// The forms without a scheme. The login and the password are taken as they are.
fn plain(line: &str, kind: &Protocol) -> Result<Line, LineProblem> {
    let Some((user, address)) = line.rsplit_once('@') else {
        return between_colons(line, kind);
    };
    let (login, password) = user.split_once(':').unwrap_or((user, ""));
    let login_first = proxy(address, login, password, kind);
    // The login and the password of `host:port:login:password` may have an @ as well.
    let address_first = || {
        let (host, rest) = split_host(line).ok()?;
        let (port, user) = rest.split_once(':')?;
        let (login, password) = user.split_once(':').unwrap_or((user, ""));
        let address = format!("{host}:{port}");
        is_address(host).then(|| proxy(&address, login, password, kind).ok())?
    };
    Ok(match (address_first(), login_first) {
        (Some(address_first), Ok(login_first)) => Line::Unclear {
            address_first,
            login_first,
        },
        (Some(sure), Err(_)) => Line::Proxy(sure),
        (None, login_first) => Line::Proxy(login_first?),
    })
}

/// The host and what comes after its colon. The brackets of an IPv6 address hide those in it.
fn split_host(line: &str) -> Result<(&str, &str), LineProblem> {
    let host_end = if line.starts_with('[') {
        line.find(']').ok_or(LineProblem::Form)? + 1
    } else {
        line.find(':').ok_or(LineProblem::Form)?
    };
    let (host, rest) = line.split_at(host_end);
    Ok((host, rest.strip_prefix(':').ok_or(LineProblem::Form)?))
}

fn between_colons(line: &str, kind: &Protocol) -> Result<Line, LineProblem> {
    let (host, rest) = split_host(line)?;
    let mut parts = rest.splitn(3, ':');
    let (Some(second), third, fourth) = (parts.next(), parts.next(), parts.next()) else {
        return Err(LineProblem::Form);
    };
    let address = format!("{host}:{second}");
    let Some(third) = third else {
        return proxy(&address, "", "", kind).map(Line::Proxy);
    };
    let Some(fourth) = fourth else {
        // `host:port:login`, a proxy that asks only for a name.
        return proxy(&address, third, "", kind).map(Line::Proxy);
    };
    let address_first = proxy(&address, third, fourth, kind);
    if host.starts_with('[') {
        return address_first.map(Line::Proxy);
    }
    // `login:password:host:port`: the last colon stands before the port.
    let login_first = || {
        let (password, address) = split_address(rest)?;
        proxy(address, host, password, kind)
    };
    let seems_port = |text: &str| text.parse::<NonZeroU16>().is_ok();
    match (seems_port(second), seems_port(fourth)) {
        (true, true) => match (address_first, login_first()) {
            (Ok(first), Ok(last)) => Ok(match (is_address(host), is_address(third)) {
                (true, false) => Line::Proxy(first),
                (false, true) => Line::Proxy(last),
                _ => Line::Unclear {
                    address_first: first,
                    login_first: last,
                },
            }),
            (Ok(sure), Err(_)) | (Err(_), Ok(sure)) => Ok(Line::Proxy(sure)),
            (Err(problem), Err(_)) => Err(problem),
        },
        (false, _) if split_address(rest).is_ok_and(|(_, address)| ends_with_port(address)) => {
            login_first().map(Line::Proxy)
        }
        _ => address_first.map(Line::Proxy),
    }
}

/// `password:host:port`, where the password may hold colons.
fn split_address(rest: &str) -> Result<(&str, &str), LineProblem> {
    let (before_port, _) = rest.rsplit_once(':').ok_or(LineProblem::Form)?;
    let (password, _) = before_port.rsplit_once(':').ok_or(LineProblem::Form)?;
    Ok((password, &rest[password.len() + 1..]))
}

fn ends_with_port(address: &str) -> bool {
    let port = address.rsplit_once(':').map(|(_, port)| port);
    port.is_some_and(|port| port.parse::<NonZeroU16>().is_ok())
}

/// An address or a name with a dot; `alice` could be a host as well, but hardly is.
fn is_address(text: &str) -> bool {
    text.contains(['.', '[']) && text.parse::<Host>().is_ok()
}

pub(super) fn proxy(
    address: &str,
    login: &str,
    password: &str,
    kind: &Protocol,
) -> Result<ListedProxy, LineProblem> {
    let (host, port) = address.rsplit_once(':').ok_or(LineProblem::Form)?;
    let (host, port) = address_of(host, port)?;
    let proxy = Proxy {
        protocol: kind.clone(),
        host,
        port,
        login: login.to_owned(),
    };
    proxy.check(password)?;
    Ok(ListedProxy {
        name: None,
        proxy,
        password: Password::new(password.to_owned()),
    })
}

/// An IPv6 address may stand in brackets.
pub(super) fn address_of(host: &str, port: &str) -> Result<(Host, NonZeroU16), LineProblem> {
    let host = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    let short = |text: &str| text.chars().take(60).collect();
    let bad_host = |_| LineProblem::Host { text: short(host) };
    // What is no number at all may be a password.
    let is_number = !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
    let bad_port = |_| {
        if is_number {
            LineProblem::Port { text: short(port) }
        } else {
            LineProblem::Form
        }
    };
    Ok((
        host.parse().map_err(bad_host)?,
        port.parse().map_err(bad_port)?,
    ))
}

/// `ss://` in its two forms: everything before `#` in base64, or only the method with the
/// password. The keys of 2022 may stand there as they are.
fn shadowsocks(rest: &str) -> Result<ListedProxy, LineProblem> {
    let (rest, name) = without_name(rest);
    let (_, query) = rest.split_once('?').unwrap_or((rest, ""));
    if query.split('&').any(|pair| pair.starts_with("plugin=")) {
        return Err(LineProblem::Plugin);
    }
    match cover_of_bare(&mut Params::from_query(query))? {
        "" => {}
        cover => return Err(carrier_problem(cover)),
    }
    let main = main_of(rest);
    let (user, address) = match (hidden(main), main.rsplit_once('@')) {
        (Some(found), _) => found,
        (None, Some((user, address))) => (Zeroizing::new(decoded(user)), address.into()),
        (None, None) => return Err(LineProblem::Form),
    };
    let (method, password) = user.split_once(':').ok_or(LineProblem::Form)?;
    let cipher = Cipher::from_name(method).ok_or_else(|| LineProblem::Cipher {
        name: method.chars().take(40).collect(),
    })?;
    let mut listed = proxy(&address, "", password, &Protocol::Shadowsocks { cipher })?;
    listed.name = name;
    Ok(listed)
}

/// What a link says before its parameters.
fn main_of(rest: &str) -> &str {
    let main = rest.split('?').next().unwrap_or(rest);
    main.trim_end_matches('/')
}

/// The user and the address when the user, or both, stand in base64.
fn hidden(main: &str) -> Option<(Zeroizing<String>, Cow<'_, str>)> {
    if let Some((user, address)) = main.rsplit_once('@') {
        let user = from_base64(user).filter(|user| user.contains(':'))?;
        return Some((user, address.into()));
    }
    let whole = from_base64(main)?;
    let (user, address) = whole.rsplit_once('@')?;
    Some((Zeroizing::new(user.to_owned()), address.to_owned().into()))
}

/// A proxy as other programs read it. Without a password the login is left out as well.
#[must_use]
pub fn link(name: &str, proxy: &Proxy, password: Option<&str>) -> String {
    let escaped = |text: &str| utf8_percent_encode(text, ESCAPED).to_string();
    let address = proxy.address();
    let user = password.map(|password| (proxy.login.as_str(), password));
    let scheme = match &proxy.protocol {
        Protocol::Shadowsocks { cipher } => {
            let method = cipher.name();
            // The keys of 2022 are in base64 already.
            let user = match password {
                None => method.to_owned(),
                Some(key) if cipher.key_bytes().is_some() => format!("{method}:{}", escaped(key)),
                Some(password) => URL_SAFE_NO_PAD.encode(format!("{method}:{password}")),
            };
            return format!("ss://{user}@{address}#{}", escaped(name));
        }
        Protocol::Unknown => {
            return match user {
                Some((login, password)) if !login.is_empty() => {
                    format!("{address}:{login}:{password}")
                }
                _ => address,
            };
        }
        Protocol::Http => "http",
        Protocol::Https { .. } => "https",
        Protocol::Socks4 => "socks4",
        Protocol::Socks5 => "socks5",
    };
    let user = match user {
        Some(("", "")) | None => String::new(),
        Some((login, "")) => format!("{}@", escaped(login)),
        Some((login, password)) => format!("{}:{}@", escaped(login), escaped(password)),
    };
    format!("{scheme}://{user}{address}#{}", escaped(name))
}

/// Everything but the letters and digits and what never needs it.
pub(super) const ESCAPED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub(super) fn without_name(rest: &str) -> (&str, Option<String>) {
    match rest.split_once('#') {
        Some((rest, name)) => {
            let name = decoded(name).trim().to_owned();
            (rest, (!name.is_empty()).then_some(name))
        }
        None => (rest, None),
    }
}

/// Both alphabets, with and without `=` at the end.
pub(super) fn from_base64(text: &str) -> Option<Zeroizing<String>> {
    let config = GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true);
    let text = decoded(text);
    let bytes = [STANDARD, URL_SAFE]
        .iter()
        .find_map(|alphabet| GeneralPurpose::new(alphabet, config).decode(&text).ok())?;
    String::from_utf8(bytes).ok().map(Zeroizing::new)
}

/// `%41` is `A`. What is not a number after `%` stays as it is.
pub(super) fn decoded(text: &str) -> String {
    percent_encoding::percent_decode_str(text)
        .decode_utf8_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANY: Protocol = Protocol::Unknown;

    /// `protocol host port login password name`, or what is wrong.
    fn told(line: &str) -> String {
        match parse_line(line, &ANY) {
            Line::Proxy(listed) => about(&listed),
            Line::Other(other) => format!("{other:?}"),
            Line::Unclear {
                address_first,
                login_first,
            } => format!("{} OR {}", about(&address_first), about(&login_first)),
            Line::Bad(problem) => format!("{problem:?}"),
        }
    }

    fn about(listed: &ListedProxy) -> String {
        let ListedProxy {
            name,
            proxy,
            password,
        } = listed;
        let protocol = match &proxy.protocol {
            Protocol::Http => "http",
            Protocol::Https { .. } => "https",
            Protocol::Socks4 => "socks4",
            Protocol::Socks5 => "socks5",
            Protocol::Shadowsocks { cipher } => cipher.name(),
            Protocol::Unknown => "?",
        };
        let name = name.as_deref().unwrap_or("-");
        let (address, login) = (proxy.address(), &proxy.login);
        format!(
            "{protocol} {address} [{login}] [{}] {name}",
            password.expose()
        )
    }

    #[test]
    fn every_form_of_a_provider_is_read() {
        for (line, wanted) in [
            ("203.0.113.10:8080", "? 203.0.113.10:8080 [] [] -"),
            (
                "203.0.113.10:8080:alice:s3cret",
                "? 203.0.113.10:8080 [alice] [s3cret] -",
            ),
            (
                "proxy.example.com:8080:alice:a:b:c",
                "? proxy.example.com:8080 [alice] [a:b:c] -",
            ),
            (
                "alice:s3cret@203.0.113.10:8080",
                "? 203.0.113.10:8080 [alice] [s3cret] -",
            ),
            (
                "alice:s3@cret@203.0.113.10:8080",
                "? 203.0.113.10:8080 [alice] [s3@cret] -",
            ),
            (
                "alice:s3cret:203.0.113.10:8080",
                "? 203.0.113.10:8080 [alice] [s3cret] -",
            ),
            (
                "alice:a:b:c:proxy.example.com:8080",
                "? proxy.example.com:8080 [alice] [a:b:c] -",
            ),
            ("http://203.0.113.10:3128", "http 203.0.113.10:3128 [] [] -"),
            (
                "http://203.0.113.10:3128/",
                "http 203.0.113.10:3128 [] [] -",
            ),
            (
                "HTTPS://a:b@proxy.example.com:443",
                "https proxy.example.com:443 [a] [b] -",
            ),
            (
                "socks5://alice:p%40ss%3A%25@proxy.example.com:1080#DE%201",
                "socks5 proxy.example.com:1080 [alice] [p@ss:%] DE 1",
            ),
            ("socks5h://1.2.3.4:1080", "socks5 1.2.3.4:1080 [] [] -"),
            ("socks4a://id@1.2.3.4:1080", "socks4 1.2.3.4:1080 [id] [] -"),
            ("[2001:db8::10]:1080", "? [2001:db8::10]:1080 [] [] -"),
            (
                "[2001:db8::10]:1080:alice:s3cret",
                "? [2001:db8::10]:1080 [alice] [s3cret] -",
            ),
            (
                "socks5://alice:p%40ss@[2001:db8::10]:1080",
                "socks5 [2001:db8::10]:1080 [alice] [p@ss] -",
            ),
            (
                "203.0.113.10:8080:alice:p@ss",
                "? 203.0.113.10:8080 [alice] [p@ss] -",
            ),
            (
                "gate.example.com:7777:me@mail.example:s3cret",
                "? gate.example.com:7777 [me@mail.example] [s3cret] -",
            ),
            (
                "[2001:db8::10]:1080:alice:p@ss",
                "? [2001:db8::10]:1080 [alice] [p@ss] -",
            ),
            ("alice:8080:x@1.2.3.4:80", "? 1.2.3.4:80 [alice] [8080:x] -"),
            ("1.2.3.4:80:alice:p://x", "? 1.2.3.4:80 [alice] [p://x] -"),
            // The password is a port, the login is not an address.
            ("1.2.3.4:80:alice:9000", "? 1.2.3.4:80 [alice] [9000] -"),
            ("alice:9000:1.2.3.4:80", "? 1.2.3.4:80 [alice] [9000] -"),
        ] {
            assert_eq!(told(line), wanted, "{line}");
        }
    }

    #[test]
    fn a_line_with_two_meanings_is_not_guessed() {
        assert_eq!(
            told("1.2.3.4:80:5.6.7.8:90"),
            "? 1.2.3.4:80 [5.6.7.8] [90] - OR ? 5.6.7.8:90 [1.2.3.4] [80] -"
        );
        assert!(told("alpha:80:beta:90").contains(" OR "));
        assert_eq!(
            told("gate.example.com:7777:me@mail.example:5555"),
            "? gate.example.com:7777 [me@mail.example] [5555] - \
             OR ? mail.example:5555 [gate.example.com] [7777:me] -"
        );
    }

    #[test]
    fn a_bad_line_tells_what_is_wrong() {
        for (line, wanted) in [
            ("hello", "Form"),
            ("1.2.3.4:70000", r#"Port { text: "70000" }"#),
            ("1.2.3.4:0", r#"Port { text: "0" }"#),
            // It may be a password.
            ("alice@example.com:s3cret", "Form"),
            ("not a host:80", r#"Host { text: "not a host" }"#),
            ("TUIC://id@h.example:443", r#"Scheme { scheme: "tuic" }"#),
            (
                "ss://cmM0LW1kNTpw@1.2.3.4:80",
                r#"Cipher { name: "rc4-md5" }"#,
            ),
            ("ss://YWVzLTI1Ni1nY206cA==@1.2.3.4:80?plugin=obfs", "Plugin"),
            (
                "ss://YWVzLTI1Ni1nY206cA==@1.2.3.4:80?type=ws&security=tls",
                r#"Carrier { name: "ws" }"#,
            ),
            (
                "ss://YWVzLTI1Ni1nY206cA==@1.2.3.4:80?security=tls",
                r#"Carrier { name: "tls" }"#,
            ),
            (
                "socks4://a:b@1.2.3.4:80",
                "Proxy { reason: PasswordNotUsed }",
            ),
            ("[::1:80", "Form"),
        ] {
            assert_eq!(told(line), wanted, "{line}");
        }
    }

    #[test]
    fn shadowsocks_links_come_in_two_forms() {
        for (line, wanted) in [
            (
                // aes-256-gcm:pa:ss
                "ss://YWVzLTI1Ni1nY206cGE6c3M@1.2.3.4:8388#My%20server",
                "aes-256-gcm 1.2.3.4:8388 [] [pa:ss] My server",
            ),
            (
                // aes-128-gcm:p@w@1.2.3.4:8388
                "ss://YWVzLTEyOC1nY206cEB3QDEuMi4zLjQ6ODM4OA==",
                "aes-128-gcm 1.2.3.4:8388 [] [p@w] -",
            ),
            (
                // chacha20-poly1305:p
                "ss://Y2hhY2hhMjAtcG9seTEzMDU6cA@1.2.3.4:8388?type=tcp",
                "chacha20-ietf-poly1305 1.2.3.4:8388 [] [p] -",
            ),
            (
                "ss://2022-blake3-aes-128-gcm:AAECAwQFBgcICQoLDA0ODw%3D%3D@h.example:1/?a=b",
                "2022-blake3-aes-128-gcm h.example:1 [] [AAECAwQFBgcICQoLDA0ODw==] -",
            ),
        ] {
            assert_eq!(told(line), wanted, "{line}");
        }
        assert_eq!(
            told("ss://2022-blake3-aes-128-gcm:short@h.example:1"),
            "Proxy { reason: Key(16) }"
        );
    }

    #[test]
    fn a_link_of_v2rayn_hides_the_user_of_a_socks_proxy() {
        for (line, wanted) in [
            // user:pa%73s?/>
            (
                "socks://dXNlcjpwYSU3M3M/Lz4@198.51.100.4:1080#A",
                "[user] [pa%73s?/>] A",
            ),
            // Nobody and nothing.
            ("socks://Og@198.51.100.4:1080", "[] [] -"),
            // user:p@ss@198.51.100.4:1080
            (
                "socks://dXNlcjpwQHNzQDE5OC41MS4xMDAuNDoxMDgw#A",
                "[user] [p@ss] A",
            ),
            (
                "socks://alice:s3cret@198.51.100.4:1080",
                "[alice] [s3cret] -",
            ),
            ("socks://alice@198.51.100.4:1080/", "[alice] [] -"),
            ("socks://198.51.100.4:1080", "[] [] -"),
        ] {
            assert_eq!(
                told(line),
                format!("socks5 198.51.100.4:1080 {wanted}"),
                "{line}"
            );
        }
        // Nobody else hides it, and a login may look so.
        let open = "socks5 198.51.100.4:1080 [dXNlcjpwYXNz] [] -";
        assert_eq!(told("socks5://dXNlcjpwYXNz@198.51.100.4:1080"), open);
    }

    fn listed(line: &str) -> Option<ListedProxy> {
        match parse_line(line, &ANY) {
            Line::Proxy(listed) => Some(listed),
            _ => None,
        }
    }

    #[test]
    fn a_link_reads_back_as_the_same_proxy() {
        for line in [
            "http://1.2.3.4:80#a",
            "https://alice:p%40ss@h.example:1#%D0%94%D0%BE%D0%BC",
            "socks4://id@1.2.3.4:80#a%20b",
            "socks5://al%3Aice:%23%25@[2001:db8::10]:1#a",
            "ss://YWVzLTI1Ni1nY206cGE6c3M@1.2.3.4:8388#My%20server",
            "ss://2022-blake3-aes-128-gcm:AAECAwQFBgcICQoLDA0ODw%3D%3D@h.example:1#a",
        ] {
            let listed = listed(line).unwrap();
            let name = listed.name.as_deref().unwrap_or_default();
            let made = link(name, &listed.proxy, Some(listed.password.expose()));
            assert_eq!(made, line);
            let open = link(name, &listed.proxy, None);
            assert!(
                !open.contains("alice") && !open.contains("p%40ss"),
                "{open}"
            );
        }
        assert_eq!(told("1.2.3.4:80:a:b"), "? 1.2.3.4:80 [a] [b] -");
    }

    #[test]
    fn a_list_keeps_the_numbers_of_its_lines() {
        let text = "\u{feff}# my proxies\r\n\r\n 1.1.1.1:80 \r\nrubbish\n2.2.2.2:90";
        let lines: Vec<_> = parse_list(text, &Protocol::Http).collect();
        let numbers: Vec<_> = lines.iter().map(|(number, _)| *number).collect();
        assert_eq!(numbers, [3, 4, 5]);
        assert!(matches!(&lines[0].1, Line::Proxy(l) if l.proxy.protocol == Protocol::Http));
        assert_eq!(lines[1].1, Line::Bad(LineProblem::Form));
    }
}
