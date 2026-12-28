//! The cookies of the whole browser. Both languages ask for them with almost the same words.

use std::sync::Arc;

use hp_domain::cookie::{Cookie, SameSite};
use serde::Deserialize as _;
use serde_json::{Value, json};

use crate::wire::Wire;
use crate::{ANSWERS_IN, DriveError, Driver, Language, text};

/// The cookies in the hands of somebody who may outlive the [`Driver`]. The browser stays open
/// until this is gone as well.
#[derive(Debug)]
pub struct Jar {
    wire: Arc<Wire>,
    language: Language,
}

impl Driver {
    #[must_use]
    pub fn jar(&self) -> Jar {
        Jar {
            wire: Arc::clone(&self.wire),
            language: self.language,
        }
    }
}

impl Jar {
    async fn ask(&self, what: &str, params: Value) -> Result<Value, DriveError> {
        let area = match self.language {
            Language::Cdp => "Storage",
            Language::Juggler => "Browser",
        };
        let method = format!("{area}.{what}Cookies");
        self.wire.call(None, &method, params, ANSWERS_IN).await
    }

    pub async fn cookies(&self) -> Result<Vec<Cookie>, DriveError> {
        let answer = self.ask("get", json!({})).await?;
        let list = answer["cookies"].as_array();
        let list = list.ok_or(DriveError::Nonsense("there are no cookies"))?;
        // Nobody can name the page such a one belongs to, not even to put it back.
        let is_nameless = |cookie: &&Value| cookie["partitionKeyOpaque"] == true;
        let named = list.iter().filter(|cookie| !is_nameless(cookie));
        named.map(read).collect()
    }

    /// Those the browser does not take are left out.
    pub async fn put(&self, cookies: &[Cookie]) -> Result<(), DriveError> {
        // Juggler does not know that a cookie can belong to a page.
        let is_known =
            |cookie: &&Cookie| self.language == Language::Cdp || cookie.partition.is_none();
        let list: Vec<Value> = cookies.iter().filter(is_known).map(write).collect();
        match self.ask("set", json!({ "cookies": list })).await {
            Err(DriveError::Refused { .. }) => {}
            put => return put.map(|_| ()),
        }
        // One bad cookie spoils all the others that come with it.
        for cookie in list {
            match self.ask("set", json!({ "cookies": [cookie] })).await {
                Err(DriveError::Refused { .. }) => {}
                put => {
                    put?;
                }
            }
        }
        Ok(())
    }

    pub async fn clear(&self) -> Result<(), DriveError> {
        self.ask("clear", json!({})).await.map(|_| ())
    }
}

#[allow(clippy::cast_possible_truncation, reason = "seconds are far within it")]
fn read(cookie: &Value) -> Result<Cookie, DriveError> {
    let expires = cookie["expires"].as_f64().filter(|at| *at > 0.);
    Ok(Cookie {
        name: text(&cookie["name"])?,
        value: text(&cookie["value"])?,
        domain: text(&cookie["domain"])?,
        path: text(&cookie["path"])?,
        expires: expires.map(|at| at as i64),
        http_only: cookie["httpOnly"] == true,
        secure: cookie["secure"] == true,
        same_site: match cookie["sameSite"].as_str() {
            Some("Strict") => Some(SameSite::Strict),
            Some("Lax") => Some(SameSite::Lax),
            Some("None") => Some(SameSite::None),
            _ => None,
        },
        partition: Option::deserialize(&cookie["partitionKey"])
            .map_err(|_| DriveError::Nonsense("a cookie belongs to no page"))?,
    })
}

/// Juggler does not take a field it does not expect, and neither a `null`.
fn write(cookie: &Cookie) -> Value {
    let mut told = json!({
        "name": cookie.name,
        "value": cookie.value,
        "domain": cookie.domain,
        "path": cookie.path,
        "httpOnly": cookie.http_only,
        "secure": cookie.secure,
    });
    if let Some(expires) = cookie.expires {
        told["expires"] = json!(expires);
    }
    // A browser drops one that is for all sites and not only for safe connections.
    let same_site = cookie.same_site;
    if let Some(same_site) = same_site.filter(|same| *same != SameSite::None || cookie.secure) {
        told["sameSite"] = json!(same_site);
    }
    if let Some(partition) = &cookie.partition {
        told["partitionKey"] = json!(partition);
    }
    told
}
