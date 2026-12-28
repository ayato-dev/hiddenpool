//! Servers that are reached with Xray: VLESS, `VMess`, Trojan and Hysteria2 (03 §5.9, §5.10).

mod extra;
pub(super) mod link;

use std::fmt;
use std::num::NonZeroU16;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Password;
use crate::host::Host;

pub use extra::Extra;

/// The longest text a link may put into one field.
const LONGEST_FIELD: usize = 4096;
/// Bytes of the open key of REALITY.
const REALITY_KEY: usize = 32;
/// Hexadecimal digits of the short id of REALITY, at most.
const SHORT_ID: usize = 16;
/// Places in the list of ports of Hysteria2, at most.
const PORT_RANGES: usize = 16;

/// Everything about a server that is not secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Server {
    #[serde(flatten)]
    pub speech: Speech,
    pub host: Host,
    pub port: NonZeroU16,
    #[serde(default)]
    pub carrier: Carrier,
    #[serde(default)]
    pub cover: Cover,
}

/// How the server is spoken to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "protocol", rename_all = "snake_case")]
pub enum Speech {
    Vless {
        /// The flow `xtls-rprx-vision`.
        #[serde(default)]
        vision: bool,
        /// A layer of its own under TLS, as the server has written it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        encryption: Option<String>,
    },
    Vmess {
        #[serde(default)]
        cipher: VmessCipher,
    },
    Trojan,
    Hysteria2 {
        /// Other ports the server listens on: `20000-30000,443`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ports: Option<String>,
        /// The speed of the line, in megabits a second. Without it Hysteria2 finds it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        up: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        down: Option<u32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub enum VmessCipher {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "aes-128-gcm")]
    Aes128Gcm,
    #[serde(rename = "chacha20-poly1305")]
    ChaCha20Poly1305,
    #[serde(rename = "none")]
    None,
    #[serde(rename = "zero")]
    Zero,
}

impl VmessCipher {
    /// The name in links and in the settings of Xray.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Aes128Gcm => "aes-128-gcm",
            Self::ChaCha20Poly1305 => "chacha20-poly1305",
            Self::None => "none",
            Self::Zero => "zero",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        let all = [
            Self::Auto,
            Self::Aes128Gcm,
            Self::ChaCha20Poly1305,
            Self::None,
            Self::Zero,
        ];
        all.into_iter().find(|cipher| cipher.name() == name)
    }
}

/// What the talk is put into.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "network", rename_all = "snake_case")]
pub enum Carrier {
    #[default]
    Raw,
    Ws(Web),
    Httpupgrade(Web),
    Grpc {
        #[serde(default)]
        service: String,
        #[serde(default)]
        multi: bool,
        #[serde(default)]
        authority: String,
    },
    Xhttp {
        #[serde(flatten)]
        web: Web,
        #[serde(default)]
        mode: String,
        /// Settings of the kind itself.
        #[serde(default, skip_serializing_if = "Extra::is_empty")]
        extra: Extra,
    },
}

/// Where a site would answer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Web {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub host: String,
}

/// What the talk looks like from outside.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "security", rename_all = "snake_case")]
pub enum Cover {
    #[default]
    None,
    Tls {
        /// The name in the certificate when it is not the host.
        #[serde(default)]
        name: String,
        #[serde(default)]
        browser: Browser,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        alpn: Vec<String>,
        #[serde(default)]
        ech: String,
        /// SHA-256 of the certificate: this one and no other. Several have commas between them.
        #[serde(default)]
        pin: String,
        /// The names to look for in the certificate instead of `name`, with commas between them.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        checked_name: String,
    },
    Reality {
        #[serde(default)]
        name: String,
        #[serde(default)]
        browser: Browser,
        public_key: String,
        #[serde(default)]
        short_id: String,
        #[serde(default)]
        spider: String,
        #[serde(default)]
        mldsa: String,
    },
}

/// The browser whose TLS is imitated. Without one the talk is seen to come from Go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Browser {
    #[default]
    Chrome,
    Firefox,
    Safari,
    Ios,
    Android,
    Edge,
}

impl Browser {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Firefox => "firefox",
            Self::Safari => "safari",
            Self::Ios => "ios",
            Self::Android => "android",
            Self::Edge => "edge",
        }
    }

    /// A name nobody knows is the one most people have.
    fn from_name(name: &str) -> Self {
        let others = [
            Self::Firefox,
            Self::Safari,
            Self::Ios,
            Self::Android,
            Self::Edge,
        ];
        let known = others.into_iter().find(|browser| browser.name() == name);
        known.unwrap_or_default()
    }
}

/// The secrets of a server.
#[derive(Clone, PartialEq, Eq)]
pub struct ServerKeys {
    /// The id of VLESS and `VMess`, the password of Trojan and Hysteria2.
    pub main: Password,
    /// The password of the disguise of Hysteria2 (`salamander`); empty when there is none.
    pub mask: Password,
}

impl fmt::Debug for ServerKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ServerKeys(..)")
    }
}

impl ServerKeys {
    /// Both as one secret, to be kept where a password is.
    #[must_use]
    pub fn write(&self) -> Password {
        if self.mask.is_empty() {
            return self.main.clone();
        }
        Password::new(format!("{}\n{}", self.main.expose(), self.mask.expose()))
    }

    /// Reads what [`Self::write`] has written.
    #[must_use]
    pub fn read(text: &str) -> Self {
        let (main, mask) = text.split_once('\n').unwrap_or((text, ""));
        Self {
            main: Password::new(main.to_owned()),
            mask: Password::new(mask.to_owned()),
        }
    }
}

/// What is wrong with a server as it was written down.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, thiserror::Error,
)]
#[serde(rename_all = "snake_case")]
pub enum ServerProblem {
    #[error("a key or a password is missing or damaged")]
    Key,
    #[error("the settings do not fit together")]
    Settings,
    #[error("the old login of `VMess` is not in use any more")]
    Old,
    #[error("nobody would look at the certificate of the server")]
    Insecure,
    #[error("nothing hides what goes to the server")]
    Open,
}

impl Speech {
    /// Whether VLESS may have the flow `xtls-rprx-vision`: only right under its cover, or with an
    /// encryption of its own.
    #[must_use]
    pub fn takes_vision(is_encrypted: bool, is_bare: bool, is_covered: bool) -> bool {
        is_encrypted || is_bare && is_covered
    }
}

impl Server {
    /// To be called when somebody has written a server down: adds what goes without saying and
    /// refuses what cannot work.
    pub fn finish(&mut self, keys: &ServerKeys) -> Result<(), ServerProblem> {
        if let Carrier::Ws(web) | Carrier::Httpupgrade(web) | Carrier::Xhttp { web, .. } =
            &self.carrier
            && let Cover::Tls { name, .. } | Cover::Reality { name, .. } = &mut self.cover
            && name.is_empty()
        {
            // The site it pretends to be is the name others would see.
            name.clone_from(&web.host);
        }
        self.check(keys)?;
        if self.is_open() {
            return Err(ServerProblem::Open);
        }
        Ok(())
    }

    /// Whether everybody on the way could read along. VLESS hides nothing by itself, and Xray goes
    /// to such a server only in the home network. Earlier versions have saved others as well.
    #[must_use]
    pub fn is_open(&self) -> bool {
        let is_bare = matches!(
            self.speech,
            Speech::Vless {
                encryption: None,
                ..
            }
        );
        is_bare && self.cover == Cover::None && !self.host.is_near()
    }

    /// A link for another program. Without `keys` there are none in it.
    #[must_use]
    pub fn link(&self, name: &str, keys: Option<&ServerKeys>) -> String {
        link::write(name, self, keys)
    }

    /// `host:port`, an IPv6 address in brackets.
    #[must_use]
    pub fn address(&self) -> String {
        self.host.with_port(self.port.get())
    }

    /// Whether the keys are there and the parts fit together, as far as it can be told without the
    /// server.
    pub fn check(&self, keys: &ServerKeys) -> Result<(), ServerProblem> {
        let main = keys.main.expose();
        if main.is_empty() || !is_text(main) || !is_text(keys.mask.expose()) {
            return Err(ServerProblem::Key);
        }
        self.check_settings()
    }

    /// The same without the keys.
    pub fn check_settings(&self) -> Result<(), ServerProblem> {
        let texts: Vec<&str> = match &self.carrier {
            Carrier::Raw => Vec::new(),
            Carrier::Ws(web) | Carrier::Httpupgrade(web) => vec![&web.path, &web.host],
            Carrier::Xhttp { web, mode, .. } => vec![&web.path, &web.host, mode],
            Carrier::Grpc {
                service, authority, ..
            } => vec![service, authority],
        };
        let mut fits = texts.into_iter().all(is_text);
        match &self.cover {
            Cover::None => {}
            Cover::Tls {
                name,
                alpn,
                ech,
                pin,
                checked_name,
                ..
            } => {
                let texts = [name, ech, pin, checked_name].into_iter();
                fits &= texts.chain(alpn).all(|text| is_text(text));
                let is_pin = |pin: &str| pin.len() == 64 && is_hex(pin);
                fits &= pin.is_empty() || pin.split(',').all(is_pin);
            }
            Cover::Reality {
                name,
                public_key,
                short_id,
                spider,
                mldsa,
                ..
            } => {
                fits &= [name, spider, mldsa].into_iter().all(|text| is_text(text));
                let key = URL_SAFE_NO_PAD.decode(public_key);
                let is_key = key.is_ok_and(|key| key.len() == REALITY_KEY);
                let is_id = short_id.len() <= SHORT_ID
                    && short_id.len().is_multiple_of(2)
                    && is_hex(short_id);
                if !is_key || !is_id {
                    return Err(ServerProblem::Key);
                }
                // It hides behind a site of its own, so nothing that looks like a site fits in.
                fits &= !matches!(self.carrier, Carrier::Ws(_) | Carrier::Httpupgrade(_));
            }
        }
        fits &= match &self.speech {
            Speech::Vless { vision, encryption } => {
                let is_bare = self.carrier == Carrier::Raw;
                let is_covered = self.cover != Cover::None;
                encryption.as_deref().is_none_or(is_text)
                    && (!vision || Speech::takes_vision(encryption.is_some(), is_bare, is_covered))
            }
            Speech::Vmess { .. } => true,
            // Without a cover the password goes over the network as it is.
            Speech::Trojan => self.cover != Cover::None,
            Speech::Hysteria2 { ports, up, down } => {
                matches!(self.cover, Cover::Tls { .. })
                    && self.carrier == Carrier::Raw
                    && ports.as_deref().is_none_or(are_ports)
                    && ![up, down].contains(&&Some(0))
            }
        };
        fits.then_some(()).ok_or(ServerProblem::Settings)
    }
}

fn is_text(text: &str) -> bool {
    text.len() <= LONGEST_FIELD && !text.contains(char::is_control)
}

fn is_hex(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `443` or `443,20000-30000`.
fn are_ports(text: &str) -> bool {
    let is_range = |range: &str| {
        let (first, last) = range.split_once('-').unwrap_or((range, range));
        let ends = (first.parse::<NonZeroU16>(), last.parse::<NonZeroU16>());
        matches!(ends, (Ok(first), Ok(last)) if first <= last)
    };
    text.split(',').count() <= PORT_RANGES && text.split(',').all(is_range)
}
