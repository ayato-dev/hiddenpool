//! Ways to the network a person has saved. The interface calls all of them proxies.

mod check;
mod conf;
mod config;
mod list;
mod proxy;
pub mod tor;
pub mod tunnel;
pub mod xray;

use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::id::{RouteId, SubscriptionId};
use crate::profile::{EngineId, RouteName};
use crate::secret::Secret;

pub use check::{Bare, CheckReport, DatagramCheck, Exit, Place, Point, SiteAnswer, Told};
pub use conf::{Conf, ConfProblem, is_conf, parse_conf};
pub use config::parse_any;
pub use list::{Line, LineProblem, Listed, ListedProxy, link, parse_line, parse_list};
pub use proxy::{
    Cipher, Hop, HopProblem, LONGEST_CHAIN, NetProblem, Protocol, Proxy, ProxyProblem,
};

/// A password on its way to the vault. Written out it is only a mark that there is one.
#[derive(Clone, Default)]
pub struct Password(Option<Arc<Secret<String>>>);

impl Password {
    /// An empty text is no password.
    #[must_use]
    pub fn new(text: String) -> Self {
        Self((!text.is_empty()).then(|| Arc::new(Secret::new(text))))
    }

    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.as_ref().map_or("", |secret| secret.expose())
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

/// How a hidden password looks where one has to be shown.
pub const HIDDEN: &str = "<set>";

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.is_empty() { "none" } else { HIDDEN })
    }
}

impl PartialEq for Password {
    fn eq(&self, other: &Self) -> bool {
        self.expose() == other.expose()
    }
}

impl Eq for Password {}

impl Serialize for Password {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(if self.is_empty() { "" } else { HIDDEN })
    }
}

impl<'de> Deserialize<'de> for Password {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}

impl JsonSchema for Password {
    fn schema_name() -> Cow<'static, str> {
        "Password".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        String::json_schema(generator)
    }
}

/// What a route consists of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Way {
    /// Straight to the site: the real address of this computer.
    Direct,
    Proxy(Proxy),
    /// Proxies one after another, each saved on its own.
    Chain {
        hops: Vec<RouteId>,
    },
    /// A VPN. Its keys are kept where the passwords are.
    Tunnel(tunnel::Tunnel),
    /// A server that is reached with Xray.
    Xray(Box<xray::Server>),
    Tor(tor::Tor),
}

/// What is wrong with a way as somebody has written it down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WayProblem {
    #[error(transparent)]
    Proxy(#[from] ProxyProblem),
    #[error(transparent)]
    Tunnel(#[from] tunnel::TunnelProblem),
    #[error(transparent)]
    Server(#[from] xray::ServerProblem),
    #[error(transparent)]
    Tor(#[from] tor::TorProblem),
}

impl Way {
    /// `host:port` of the server that sees the traffic first, if the settings name one.
    #[must_use]
    pub fn address(&self) -> Option<String> {
        match self {
            Self::Proxy(proxy) => Some(proxy.address()),
            Self::Xray(server) => Some(server.address()),
            Self::Tunnel(tunnel) => {
                let peer = tunnel.peers.first()?;
                Some(peer.host.with_port(peer.port.get()))
            }
            Self::Direct | Self::Chain { .. } | Self::Tor(_) => None,
        }
    }

    /// Whether the settings may be used. They come from links, files and agents, and Tor and Xray
    /// are told a part of them as it stands. Whether the proxies of a chain exist is a question to
    /// the database.
    pub fn check_settings(&self) -> Result<(), WayProblem> {
        match self {
            Self::Direct | Self::Chain { .. } => {}
            Self::Proxy(proxy) => proxy.check_settings()?,
            Self::Tunnel(tunnel) => tunnel.check()?,
            Self::Xray(server) => server.check_settings()?,
            Self::Tor(tor) => tor.check_settings()?,
        }
        Ok(())
    }

    /// The same, and whether the `password` goes with them.
    pub fn check(&self, password: &str) -> Result<(), WayProblem> {
        match self {
            Self::Direct | Self::Chain { .. } => {}
            Self::Proxy(proxy) => proxy.check(password)?,
            Self::Tunnel(tunnel) => {
                tunnel.check()?;
                tunnel::TunnelKeys::read(password, tunnel.peers.len())?;
            }
            Self::Xray(server) => server.check(&xray::ServerKeys::read(password))?,
            Self::Tor(tor) => tor.check(password)?,
        }
        Ok(())
    }

    /// The program of somebody else that has to be here to go this way.
    #[must_use]
    pub fn program(&self) -> Option<EngineId> {
        match self {
            Self::Xray(_) => Some(EngineId::XRAY),
            Self::Tor(_) => Some(EngineId::TOR),
            Self::Direct | Self::Proxy(_) | Self::Chain { .. } | Self::Tunnel(_) => None,
        }
    }
}

/// A way together with its secrets: what the network process needs to go it.
#[derive(Debug)]
pub enum FullWay {
    /// One after another. Without any it is the straight way.
    Proxies(Vec<Hop>),
    Tunnel(Box<tunnel::Tunnel>, tunnel::TunnelKeys),
    Xray(Box<xray::Server>, xray::ServerKeys),
    /// With the bridges of the person, one a line.
    Tor(tor::Tor, Password),
}

impl FullWay {
    /// See [`Way::program`].
    #[must_use]
    pub fn program(&self) -> Option<EngineId> {
        match self {
            Self::Xray(..) => Some(EngineId::XRAY),
            Self::Tor(..) => Some(EngineId::TOR),
            Self::Proxies(_) | Self::Tunnel(..) => None,
        }
    }

    /// Nothing for the other kinds.
    #[must_use]
    pub fn proxies(&self) -> &[Hop] {
        match self {
            Self::Proxies(hops) => hops,
            Self::Tunnel(..) | Self::Xray(..) | Self::Tor(..) => &[],
        }
    }
}

/// A saved route without its secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteCard {
    pub id: RouteId,
    pub name: RouteName,
    #[serde(flatten)]
    pub way: Way,
    #[serde(default)]
    pub password: PasswordState,
    pub created_at: i64,
    pub updated_at: i64,
    /// The subscription it came with. It is changed there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscription: Option<SubscriptionId>,
    /// The subscription does not name it any more, or not in a form this version can use.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_gone: bool,
    /// Nobody is told when it shows another address of the same country.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignores_new_address: bool,
    /// How many profiles outside the bin go this way.
    pub profiles: u32,
    /// `None` after a change: the old result is about another proxy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check: Option<CheckReport>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PasswordState {
    #[default]
    None,
    Set,
    /// There was one, but the key to it is gone.
    Lost,
}

impl RouteCard {
    /// The direct way is always there and cannot be changed.
    #[must_use]
    pub fn is_built_in(&self) -> bool {
        self.id == RouteId::DIRECT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_never_shows_itself() {
        let password: Password = serde_json::from_str("\"s3cret\"").unwrap();
        assert_eq!(password.expose(), "s3cret");
        assert_eq!(format!("{password:?}"), HIDDEN);
        assert_eq!(serde_json::to_string(&password).unwrap(), "\"<set>\"");
        assert!(Password::new(String::new()).is_empty());
        assert_eq!(serde_json::to_string(&Password::default()).unwrap(), "\"\"");
    }

    #[test]
    fn a_card_is_flat_json() {
        let json = serde_json::json!({
            "id": "00000000-0000-0000-0000-000000000001", "name": "DE", "kind": "proxy",
            "protocol": "socks5", "host": "1.1.1.1", "port": 1080, "login": "a",
            "password": "set", "created_at": 1, "updated_at": 2, "profiles": 3
        });
        let card: RouteCard = serde_json::from_value(json.clone()).unwrap();
        assert!(matches!(&card.way, Way::Proxy(proxy) if proxy.address() == "1.1.1.1:1080"));
        assert_eq!(serde_json::to_value(&card).unwrap(), json);
    }
}
