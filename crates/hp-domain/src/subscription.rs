//! Subscriptions: addresses that give a list of servers, read again from time to time
//! (03 §9.7).

use std::net::IpAddr;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::host::Host;
use crate::id::SubscriptionId;
use crate::profile::RouteName;
use crate::route::{Line, Listed, Protocol, Way, parse_any};

/// How often a subscription is read when neither side has said it.
pub const USUAL_HOURS: u32 = 24;
const HOURS: std::ops::RangeInclusive<u32> = 1..=168;
/// No provider has so many servers, not even one that counts every session as one.
const MOST_SERVERS: usize = 50_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubscriptionCard {
    pub id: SubscriptionId,
    pub name: RouteName,
    /// Where it comes from. The whole address is a secret.
    pub host: String,
    pub refresh_hours: u32,
    /// When it was read the last time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<i64>,
    /// When it was asked the last time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tried_at: Option<i64>,
    /// What was wrong the last time: why it could not be read, or that not all of its servers can
    /// be used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<FetchProblem>,
    #[serde(default)]
    pub usage: Usage,
    /// The servers that came with it, and how many of them did not come the last time.
    pub routes: u32,
    pub gone: u32,
}

/// What the provider tells about the plan of the person.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Usage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    /// Milliseconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<i64>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, thiserror::Error,
)]
#[serde(tag = "problem", rename_all = "snake_case")]
pub enum FetchProblem {
    #[error("this is not the address of a subscription")]
    Address,
    #[error("the key to the address is lost")]
    AddressLost,
    #[error("no connection to the subscription")]
    Network,
    #[error("the program goes online through a proxy, and nothing comes through it")]
    Proxy,
    #[error("the subscription answers with {status}")]
    Refused { status: u16 },
    #[error("the answer is longer than any list")]
    TooLarge,
    #[error("there are no servers in the answer")]
    Nothing,
    /// They are of kinds this version does not know, or are not safe.
    #[error("{count} servers of the subscription cannot be used")]
    Unsupported { count: u32 },
}

/// The address of a subscription, if the text is one. A proxy written as `https://host:port`
/// has no path.
#[must_use]
pub fn address_of(text: &str) -> Option<url::Url> {
    let text = text.trim();
    if text.contains(char::is_whitespace) {
        return None;
    }
    let url = url::Url::parse(text).ok()?;
    let is_page = url.path().len() > 1 || url.query().is_some();
    (matches!(url.scheme(), "https" | "http") && url.host().is_some() && is_page).then_some(url)
}

/// An answer of a subscription, understood.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub name: Option<String>,
    pub refresh_hours: Option<u32>,
    pub usage: Usage,
    pub servers: Vec<Listed>,
    /// How many more there are that cannot be used.
    pub unsupported: u32,
}

impl Answer {
    /// `header` finds a header of the answer by its name.
    pub fn read(body: &str, header: impl Fn(&str) -> Option<String>) -> Result<Self, FetchProblem> {
        let lines =
            parse_any(body, &Protocol::Unknown, MOST_SERVERS).ok_or(FetchProblem::TooLarge)?;
        let mut unsupported = 0;
        let servers = lines.into_iter().filter_map(|(_, line)| match line {
            Line::Other(listed) => Some(listed),
            Line::Proxy(listed) => Some(listed.into()),
            Line::Unclear { address_first, .. } => Some(address_first.into()),
            Line::Bad(problem) => {
                unsupported += u32::from(problem.is_about_a_server());
                None
            }
        });
        let servers: Vec<_> = servers.filter(leads_somewhere).collect();
        if servers.is_empty() {
            return Err(match unsupported {
                0 => FetchProblem::Nothing,
                count => FetchProblem::Unsupported { count },
            });
        }
        let hours = header("profile-update-interval").and_then(|text| text.trim().parse().ok());
        Ok(Self {
            name: header("profile-title").and_then(|title| title_of(&title)),
            refresh_hours: hours.filter(|hours| HOURS.contains(hours)),
            usage: header("subscription-userinfo").map_or_default(|text| usage_of(&text)),
            servers,
            unsupported,
        })
    }
}

/// Providers put news into the list as servers at an address of nobody.
fn leads_somewhere(listed: &Listed) -> bool {
    let host = match &listed.way {
        Way::Proxy(proxy) => &proxy.host,
        Way::Xray(server) => &server.host,
        _ => return true,
    };
    !matches!(host, Host::Ip(ip) if ip.is_unspecified() || is_own(*ip))
}

fn is_own(ip: IpAddr) -> bool {
    ip.is_loopback()
}

/// `base64:...` or the text itself.
fn title_of(text: &str) -> Option<String> {
    let title = match text.trim().strip_prefix("base64:") {
        Some(hidden) => String::from_utf8(STANDARD.decode(hidden.trim()).ok()?).ok()?,
        None => text.to_owned(),
    };
    let title = title.trim().to_owned();
    (!title.is_empty()).then_some(title)
}

/// `upload=1; download=2; total=3; expire=4`.
fn usage_of(text: &str) -> Usage {
    let number = |name: &str| {
        let mut pairs = text.split(';').filter_map(|pair| pair.split_once('='));
        let (_, value) = pairs.find(|(key, _)| key.trim().eq_ignore_ascii_case(name))?;
        value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| *value >= 0.)
    };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a number of bytes; a float only because some write 1e10"
    )]
    let bytes = |name: &str| number(name).map(|value| value as u64);
    // Zero is how "without an end" is written.
    let some = |value: Option<u64>| value.filter(|value| *value > 0);
    let used = match (bytes("upload"), bytes("download")) {
        (None, None) => None,
        (up, down) => Some(up.unwrap_or(0).saturating_add(down.unwrap_or(0))),
    };
    let ends = some(bytes("expire")).and_then(|seconds| i64::try_from(seconds).ok());
    Usage {
        used,
        total: some(bytes("total")),
        ends_at: ends.and_then(|seconds| seconds.checked_mul(1000)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "trojan://a@h.example:443#A\ntrojan://a@127.0.0.1:1#3%20days%20left\n\
                        rubbish\nsocks5://1.2.3.4:1080#B";

    #[test]
    fn an_answer_is_a_list_with_news_in_its_headers() {
        let headers = [
            (
                "subscription-userinfo",
                "upload=455727941; download=6174315083; total=107374182400; expire=1798675200",
            ),
            ("profile-update-interval", "12"),
            ("profile-title", "base64:0JzQvtGPINC/0L7QtNC/0LjRgdC60LA="),
        ];
        let header = |name: &str| {
            let found = headers.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| (*value).to_owned())
        };
        let answer = Answer::read(LIST, header).unwrap();
        let names: Vec<_> = answer
            .servers
            .iter()
            .map(|listed| listed.name.as_deref())
            .collect();
        assert_eq!(names, [Some("A"), Some("B")]);
        assert_eq!(answer.unsupported, 0, "rubbish is no server");
        assert_eq!(answer.name.as_deref(), Some("Моя подписка"));
        assert_eq!(answer.refresh_hours, Some(12));
        let usage = Usage {
            used: Some(6_630_043_024),
            total: Some(107_374_182_400),
            ends_at: Some(1_798_675_200_000),
        };
        assert_eq!(answer.usage, usage);
    }

    #[test]
    fn an_answer_without_servers_is_told_about() {
        for body in [
            "",
            "<html>\n<link href=\"https://h.example/a.css\">\n<a href=\"tg://a\">b</a></html>",
            "trojan://a@0.0.0.0:1#expired",
        ] {
            assert_eq!(
                Answer::read(body, |_| None),
                Err(FetchProblem::Nothing),
                "{body}"
            );
        }
        let unknown = "tuic://a:b@h.example:443#A\ntrojan://a@h.example:443?allowInsecure=1#B";
        assert_eq!(
            Answer::read(unknown, |_| None),
            Err(FetchProblem::Unsupported { count: 2 })
        );
        let some = Answer::read(&format!("{LIST}\n{unknown}"), |_| None).unwrap();
        assert_eq!((some.servers.len(), some.unsupported), (2, 2));
        let endless = "1.2.3.4:80\n".repeat(MOST_SERVERS + 1);
        let refused = Answer::read(&endless, |_| None);
        assert_eq!(refused, Err(FetchProblem::TooLarge));
        let usage = usage_of("upload=0; download=0; total=0; expire=");
        assert_eq!(
            (usage.used, usage.total, usage.ends_at),
            (Some(0), None, None)
        );
    }

    #[test]
    fn a_proxy_is_not_a_subscription() {
        for text in [
            "https://sub.example.com/api/v1/client?token=a",
            "http://sub.example.com:8080/s/a",
            " https://example.com/?a=b ",
        ] {
            assert!(address_of(text).is_some(), "{text}");
        }
        for text in [
            "https://proxy.example.com:443",
            "https://a:b@proxy.example.com:443/",
            "vless://a@h.example:443/x?a=b",
            "https://a.example/b https://c.example/d",
            "1.2.3.4:80",
        ] {
            assert!(address_of(text).is_none(), "{text}");
        }
    }
}
