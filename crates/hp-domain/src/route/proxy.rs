//! A proxy server: where it is, how to speak to it and what it asks for.

use std::num::NonZeroU16;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::host::Host;
use crate::secret::Secret;

/// The longest login or password `SOCKS5` can carry (RFC 1929), in bytes.
const SOCKS_FIELD: usize = 255;
const LONGEST_PASSWORD: usize = 1024;

/// Most proxies one after another.
pub const LONGEST_CHAIN: usize = 5;

/// How a proxy is spoken to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "protocol", rename_all = "snake_case")]
pub enum Protocol {
    Http,
    Https {
        /// The name in the certificate when it is not the name of the host.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server_name: Option<Host>,
        /// Any certificate will do.
        #[serde(default)]
        insecure: bool,
    },
    Socks4,
    Socks5,
    Shadowsocks {
        cipher: Cipher,
    },
    /// Written down without a kind. The first check finds out whether it is `SOCKS5` or
    /// HTTP.
    Unknown,
}

/// The ciphers of `Shadowsocks` that are still safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Cipher {
    #[serde(rename = "aes-128-gcm")]
    Aes128Gcm,
    #[serde(rename = "aes-256-gcm")]
    Aes256Gcm,
    #[serde(rename = "chacha20-ietf-poly1305")]
    ChaCha20Poly1305,
    #[serde(rename = "2022-blake3-aes-128-gcm")]
    Blake3Aes128Gcm,
    #[serde(rename = "2022-blake3-aes-256-gcm")]
    Blake3Aes256Gcm,
    #[serde(rename = "2022-blake3-chacha20-poly1305")]
    Blake3ChaCha20Poly1305,
}

impl Cipher {
    pub const ALL: [Self; 6] = [
        Self::Aes128Gcm,
        Self::Aes256Gcm,
        Self::ChaCha20Poly1305,
        Self::Blake3Aes128Gcm,
        Self::Blake3Aes256Gcm,
        Self::Blake3ChaCha20Poly1305,
    ];

    /// The name servers and links use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Aes128Gcm => "aes-128-gcm",
            Self::Aes256Gcm => "aes-256-gcm",
            Self::ChaCha20Poly1305 => "chacha20-ietf-poly1305",
            Self::Blake3Aes128Gcm => "2022-blake3-aes-128-gcm",
            Self::Blake3Aes256Gcm => "2022-blake3-aes-256-gcm",
            Self::Blake3ChaCha20Poly1305 => "2022-blake3-chacha20-poly1305",
        }
    }

    /// Some of them have several names.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "aead_aes_128_gcm" => Self::Aes128Gcm,
            "aead_aes_256_gcm" => Self::Aes256Gcm,
            "chacha20-poly1305" | "aead_chacha20_poly1305" => Self::ChaCha20Poly1305,
            name => Self::ALL.into_iter().find(|cipher| cipher.name() == name)?,
        })
    }

    /// The ciphers of 2022 take a key of an exact length instead of a password.
    pub fn key_bytes(self) -> Option<usize> {
        match self {
            Self::Aes128Gcm | Self::Aes256Gcm | Self::ChaCha20Poly1305 => None,
            Self::Blake3Aes128Gcm => Some(16),
            Self::Blake3Aes256Gcm | Self::Blake3ChaCha20Poly1305 => Some(32),
        }
    }

    /// Several keys in a row, for a server of many people.
    fn takes_a_row_of_keys(self) -> bool {
        matches!(self, Self::Blake3Aes128Gcm | Self::Blake3Aes256Gcm)
    }
}

/// Everything about a proxy that is not secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Proxy {
    #[serde(flatten)]
    pub protocol: Protocol,
    pub host: Host,
    pub port: NonZeroU16,
    /// Empty when the proxy lets everybody in.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub login: String,
}

/// What is wrong with a proxy as it was written down.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, thiserror::Error,
)]
#[serde(rename_all = "snake_case")]
pub enum ProxyProblem {
    #[error("the login is too long or has control characters")]
    Login,
    #[error("this kind of proxy has no login")]
    LoginNotUsed,
    #[error("the password is too long or has control characters")]
    Password,
    #[error("this kind of proxy has no password")]
    PasswordNotUsed,
    #[error("a password is needed")]
    PasswordMissing,
    #[error("the key must be {0} bytes in base64")]
    Key(usize),
}

impl ProxyProblem {
    /// The key of the words for it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Login => "proxy_login",
            Self::LoginNotUsed => "proxy_login_not_used",
            Self::Password => "proxy_password",
            Self::PasswordNotUsed => "proxy_password_not_used",
            Self::PasswordMissing => "proxy_password_missing",
            Self::Key(_) => "proxy_key",
        }
    }
}

impl Proxy {
    /// Whether it is a program of this computer or of the home network. Such a one is switched on
    /// and off by hand.
    #[must_use]
    pub fn is_near(&self) -> bool {
        self.host.is_near()
    }

    /// `host:port`, an IPv6 address in brackets.
    #[must_use]
    pub fn address(&self) -> String {
        self.host.with_port(self.port.get())
    }

    /// Checks the login against what the protocol can carry.
    pub fn check_settings(&self) -> Result<(), ProxyProblem> {
        match &self.protocol {
            Protocol::Shadowsocks { .. } if !self.login.is_empty() => {
                Err(ProxyProblem::LoginNotUsed)
            }
            // The colon ends the login in the header of these two.
            Protocol::Http | Protocol::Https { .. } if self.login.contains(':') => {
                Err(ProxyProblem::Login)
            }
            _ if self.login.len() > SOCKS_FIELD || has_control(&self.login) => {
                Err(ProxyProblem::Login)
            }
            _ => Ok(()),
        }
    }

    /// The same, and the password.
    pub fn check(&self, password: &str) -> Result<(), ProxyProblem> {
        self.check_settings()?;
        let longest = match &self.protocol {
            Protocol::Shadowsocks { .. } if password.is_empty() => {
                return Err(ProxyProblem::PasswordMissing);
            }
            Protocol::Shadowsocks { cipher } => match cipher.key_bytes() {
                Some(bytes) => return check_keys(password, bytes, cipher.takes_a_row_of_keys()),
                None => LONGEST_PASSWORD,
            },
            Protocol::Socks4 if !password.is_empty() => return Err(ProxyProblem::PasswordNotUsed),
            Protocol::Http | Protocol::Https { .. } => LONGEST_PASSWORD,
            Protocol::Socks4 | Protocol::Socks5 | Protocol::Unknown => SOCKS_FIELD,
        };
        let fits = password.len() <= longest && !has_control(password);
        fits.then_some(()).ok_or(ProxyProblem::Password)
    }
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

fn check_keys(text: &str, bytes: usize, row: bool) -> Result<(), ProxyProblem> {
    let is_key = |part: &str| {
        STANDARD
            .decode(part)
            .map(Zeroizing::new)
            .is_ok_and(|key| key.len() == bytes)
    };
    let fits = if row {
        text.split(':').all(is_key)
    } else {
        is_key(text)
    };
    fits.then_some(()).ok_or(ProxyProblem::Key(bytes))
}

/// A proxy together with its password: what the network process needs to use it.
#[derive(Debug)]
pub struct Hop {
    pub proxy: Proxy,
    /// Empty when there is none.
    pub password: Secret<String>,
}

/// What went wrong on the way to a site.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, thiserror::Error,
)]
#[serde(rename_all = "snake_case")]
pub enum NetProblem {
    #[error("the name of the proxy was not found")]
    ServerNotFound,
    #[error("the proxy refuses connections")]
    ServerRefused,
    #[error("the proxy does not answer")]
    ServerSilent,
    #[error("the proxy rejected the login or the password")]
    Rejected,
    #[error("the certificate of the proxy is not trusted")]
    Certificate,
    #[error("no TLS with the proxy")]
    Tls,
    #[error("the server answers like an HTTP proxy")]
    SpeaksHttp,
    #[error("the server answers like a SOCKS5 proxy")]
    SpeaksSocks5,
    #[error("the answer of the proxy makes no sense")]
    Nonsense,
    #[error("the server is neither a SOCKS5 nor an HTTP proxy")]
    UnknownKind,
    #[error("the proxy closed the connection")]
    HungUp,
    #[error("the proxy could not reach the site")]
    Unreachable,
    #[error("the site refused the connection")]
    SiteRefused,
    #[error("the site does not answer")]
    SiteSilent,
    #[error("the name of the site was not found")]
    SiteNotFound,
    #[error("the way has no such network")]
    NoNetwork,
    #[error("the destination is not allowed")]
    Forbidden,
    /// Like the one before, but nobody answers there: a device without a proxy waits in vain.
    #[error("the destination is not allowed, and leads nowhere")]
    Nowhere,
    #[error("the program that speaks to the server is not here")]
    ProgramMissing,
    /// Smart App Control or an antivirus.
    #[error("Windows does not let the program start that speaks to the server")]
    ProgramBlocked,
    #[error("the program that speaks to the server does not work")]
    ProgramFailed,
    /// Xray does not go to such a server.
    #[error("nothing hides what goes to the server")]
    Open,
    #[error("Tor does not get into its network")]
    TorSilent,
    /// An antivirus takes it away and leaves Tor itself.
    #[error("the program that speaks to the bridges of Tor is not here")]
    TransportMissing,
    /// Only without a proxy. A VPN of the computer has broken off, or another one has begun.
    #[error("this computer goes online from another address")]
    Moved,
}

impl NetProblem {
    /// Whether the proxy is to blame and not the site behind it.
    #[must_use]
    pub fn is_about_the_proxy(self) -> bool {
        !matches!(
            self,
            Self::Unreachable
                | Self::SiteRefused
                | Self::SiteSilent
                | Self::SiteNotFound
                | Self::NoNetwork
                | Self::Forbidden
                | Self::Nowhere
        )
    }
}

/// A problem and the proxy it happened at, counted from zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HopProblem {
    pub hop: usize,
    pub problem: NetProblem,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proxy(protocol: Protocol, login: &str) -> Proxy {
        Proxy {
            protocol,
            host: "proxy.example.com".parse().unwrap(),
            port: NonZeroU16::new(1080).unwrap(),
            login: login.into(),
        }
    }

    fn https() -> Protocol {
        Protocol::Https {
            server_name: None,
            insecure: false,
        }
    }

    #[test]
    fn a_login_and_a_password_must_fit_the_protocol() {
        let long = "я".repeat(128);
        assert_eq!(proxy(Protocol::Socks5, "alice").check("p:@% ж"), Ok(()));
        assert_eq!(proxy(Protocol::Socks5, "").check(""), Ok(()));
        assert_eq!(
            proxy(Protocol::Socks5, &long).check(""),
            Err(ProxyProblem::Login)
        );
        assert_eq!(
            proxy(Protocol::Socks5, "a").check(&long),
            Err(ProxyProblem::Password)
        );
        assert_eq!(proxy(https(), "a").check(&long), Ok(()));
        assert_eq!(proxy(https(), "a:b").check("c"), Err(ProxyProblem::Login));
        assert_eq!(
            proxy(Protocol::Http, "a").check("a\r\nb"),
            Err(ProxyProblem::Password)
        );
        assert_eq!(
            proxy(Protocol::Http, "a\n").check(""),
            Err(ProxyProblem::Login)
        );
        assert_eq!(proxy(Protocol::Socks4, "id").check(""), Ok(()));
        assert_eq!(
            proxy(Protocol::Socks4, "id").check("p"),
            Err(ProxyProblem::PasswordNotUsed)
        );
    }

    #[test]
    fn shadowsocks_takes_a_password_or_a_key_of_the_right_length() {
        let with = |cipher| proxy(Protocol::Shadowsocks { cipher }, "");
        let (short, long) = (STANDARD.encode([7; 16]), STANDARD.encode([7; 32]));
        assert_eq!(with(Cipher::Aes256Gcm).check("anything"), Ok(()));
        assert_eq!(
            with(Cipher::Aes256Gcm).check(""),
            Err(ProxyProblem::PasswordMissing)
        );
        assert_eq!(with(Cipher::Blake3Aes128Gcm).check(&short), Ok(()));
        assert_eq!(
            with(Cipher::Blake3Aes128Gcm).check(&long),
            Err(ProxyProblem::Key(16))
        );
        assert_eq!(
            with(Cipher::Blake3Aes256Gcm).check(&format!("{long}:{long}")),
            Ok(())
        );
        assert_eq!(
            with(Cipher::Blake3ChaCha20Poly1305).check(&format!("{long}:{long}")),
            Err(ProxyProblem::Key(32))
        );
    }

    #[test]
    fn a_proxy_is_kept_as_flat_json() {
        let https = Protocol::Https {
            server_name: None,
            insecure: true,
        };
        let json = serde_json::to_value(proxy(https, "")).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "protocol": "https", "insecure": true, "host": "proxy.example.com", "port": 1080
            })
        );
        for cipher in Cipher::ALL {
            let written = serde_json::to_value(cipher).unwrap();
            assert_eq!(written, cipher.name());
            assert_eq!(
                Cipher::from_name(&cipher.name().to_uppercase()),
                Some(cipher)
            );
        }
        let proxy = proxy(
            Protocol::Shadowsocks {
                cipher: Cipher::Aes256Gcm,
            },
            "",
        );
        let json = serde_json::to_string(&proxy).unwrap();
        assert_eq!(serde_json::from_str::<Proxy>(&json).unwrap(), proxy);
    }
}
