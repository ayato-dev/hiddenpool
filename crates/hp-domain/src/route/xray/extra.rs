//! The settings XHTTP takes besides those every server has.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::host::Host;

/// They go into the settings of Xray as they stand, and half of a server can be among them:
/// where the answers come from. Some of what Xray takes there reads and writes files of this
/// computer, runs scripts or chooses a network card, so only what is known gets in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(from = "Map<String, Value>")]
pub struct Extra(Map<String, Value>);

/// What the Xray of our list knows of this kind, whatever it stands in. A newer one may know more.
const KNOWN: [&str; 61] = [
    // Of XHTTP.
    "path",
    "host",
    "mode",
    "headers",
    "xPaddingBytes",
    "xPaddingObfsMode",
    "xPaddingKey",
    "xPaddingHeader",
    "xPaddingPlacement",
    "xPaddingMethod",
    "uplinkHTTPMethod",
    "sessionIDPlacement",
    "sessionIDKey",
    "sessionIDTable",
    "sessionIDLength",
    "seqPlacement",
    "seqKey",
    "uplinkDataPlacement",
    "uplinkDataKey",
    "uplinkChunkSize",
    "noGRPCHeader",
    "noSSEHeader",
    "scMaxEachPostBytes",
    "scMinPostsIntervalMs",
    "scMaxBufferedPosts",
    "scStreamUpServerSecs",
    "xmux",
    "maxConcurrency",
    "maxConnections",
    "cMaxReuseTimes",
    "hMaxRequestTimes",
    "hMaxReusableSecs",
    "hKeepAlivePeriod",
    "extra",
    // Of the server the answers come from.
    "downloadSettings",
    "address",
    "port",
    "method",
    "network",
    "xhttpSettings",
    "splithttpSettings",
    "security",
    "tlsSettings",
    "realitySettings",
    "serverName",
    "fingerprint",
    "alpn",
    "allowInsecure",
    "enableSessionResumption",
    "minVersion",
    "maxVersion",
    "cipherSuites",
    "curvePreferences",
    "pinnedPeerCertSha256",
    "verifyPeerCertByName",
    "echConfigList",
    "publicKey",
    "password",
    "shortId",
    "spiderX",
    "mldsa65Verify",
];

impl From<Map<String, Value>> for Extra {
    fn from(told: Map<String, Value>) -> Self {
        Self(known_of(told))
    }
}

impl Extra {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

fn known_of(told: Map<String, Value>) -> Map<String, Value> {
    let known = told.into_iter().filter_map(|(key, value)| {
        // Xray reads its settings without looking at the case.
        let mut names = KNOWN.into_iter();
        let name = names.find(|name| key.eq_ignore_ascii_case(name))?;
        let value = match name {
            // Their names are up to the server.
            "headers" => value,
            // Xray would look for some of what is no host among its variables.
            "address" => value
                .as_str()
                .is_some_and(|text| text.parse::<Host>().is_ok())
                .then_some(value)?,
            _ => known_in(value),
        };
        Some((name.to_owned(), value))
    });
    known.collect()
}

fn known_in(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(known_of(map)),
        Value::Array(items) => items.into_iter().map(known_in).collect(),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(told: Value) -> Value {
        let extra: Extra = serde_json::from_value(told).unwrap();
        serde_json::to_value(extra).unwrap()
    }

    #[test]
    fn what_a_server_needs_comes_through() {
        let told = json!({
            "headers": { "X-Any-Name": "1" }, "xPaddingBytes": "100-1000",
            "xmux": { "maxConcurrency": "1-3", "hKeepAlivePeriod": 0 },
            "downloadSettings": {
                "address": "b.example", "port": 443, "network": "xhttp", "security": "reality",
                "realitySettings": { "serverName": "c.example", "publicKey": "a", "shortId": "" },
                "xhttpSettings": { "path": "/a", "extra": { "noSSEHeader": true } }
            }
        });
        assert_eq!(read(told.clone()), told);
    }

    #[test]
    fn nothing_touches_the_files_and_the_network_of_this_computer() {
        let told = json!({
            "xmux": { "maxConnections": 1 },
            "sockopt": { "interface": "eth0" },
            "downloadSettings": {
                "address": "b.example",
                "tlsSettings": {
                    "serverName": "b.example", "MasterKeyLog": "C:/keys.txt",
                    "certificates": [{ "certificateFile": "C:/a" }],
                    "echSockopt": { "interface": "eth0" }
                },
                // The long s and the sign of kelvin are letters for Xray.
                "\u{17f}oc\u{212a}opt": { "interface": "eth0" },
                "xdriveSettings": { "service": "local", "remoteFolder": "C:/a" },
                "finalmask": { "udp": [{ "type": "noise", "settings": { "script": "x" } }] },
                "xhttpSettings": { "extra": { "downloadSettings": { "sockopt": {} } } }
            }
        });
        let wanted = json!({
            "xmux": { "maxConnections": 1 },
            "downloadSettings": {
                "address": "b.example",
                "tlsSettings": { "serverName": "b.example" },
                "xhttpSettings": { "extra": { "downloadSettings": {} } }
            }
        });
        assert_eq!(read(told), wanted);
        let variable = json!({ "downloadSettings": { "address": "env:TEMP" } });
        assert_eq!(read(variable), json!({ "downloadSettings": {} }));
    }
}
