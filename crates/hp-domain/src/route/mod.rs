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
use crate::text::text_key;

pub use check::{CheckReport, DatagramCheck, Exit, Place, Point, Told};
pub use conf::{Conf, ConfProblem, is_conf, parse_conf};
pub use config::parse_config;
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

impl Way {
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
    /// The subscription does not name it any more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_gone: bool,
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

/// `base`, then `base 2`, `base 3` and so on: the first one whose
/// [`text_key`] is not taken.
#[must_use]
pub fn free_name(base: &RouteName, is_taken: impl Fn(&str) -> bool) -> RouteName {
    if !is_taken(&base.key()) {
        return base.clone();
    }
    let numbered = (2_usize..).find_map(|number| {
        let number = number.to_string();
        let room = RouteName::MAX_CHARS - number.len() - 1;
        let start: String = base.as_str().chars().take(room).collect();
        let name = format!("{} {number}", start.trim_end());
        (!is_taken(&text_key(&name))).then_some(name)
    });
    // There are more numbers than names.
    numbered
        .and_then(|name| RouteName::new(&name).ok())
        .unwrap_or_else(|| base.clone())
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
    fn a_taken_name_gets_a_number() {
        let name = |text: &str| RouteName::new(text).unwrap();
        let long = "a".repeat(100);
        let taken = |key: &str| ["de", "de 2", &long].contains(&key);
        assert_eq!(free_name(&name("NL"), taken), name("NL"));
        assert_eq!(free_name(&name("DE"), taken), name("DE 3"));
        assert_eq!(
            free_name(&name(&"A".repeat(100)), taken),
            name(&format!("{} 2", "A".repeat(98)))
        );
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
