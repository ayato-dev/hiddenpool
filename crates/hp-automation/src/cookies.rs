//! The cookies of the whole browser. Both languages ask for them with almost the same words.

use hp_domain::cookie::{Cookie, SameSite};
use serde_json::{Value, json};

use crate::{ANSWERS_IN, DriveError, Driver, Language, text};

impl Driver {
    async fn ask_of_cookies(&self, what: &str, params: Value) -> Result<Value, DriveError> {
        let area = match self.language {
            Language::Cdp => "Storage",
            Language::Juggler => "Browser",
        };
        let method = format!("{area}.{what}Cookies");
        self.wire.call(None, &method, params, ANSWERS_IN).await
    }

    pub async fn cookies(&self) -> Result<Vec<Cookie>, DriveError> {
        let answer = self.ask_of_cookies("get", json!({})).await?;
        let list = answer["cookies"].as_array();
        let list = list.ok_or(DriveError::Nonsense("there are no cookies"))?;
        list.iter().map(read).collect()
    }

    /// Those the browser does not take are left out.
    pub async fn put_cookies(&self, cookies: &[Cookie]) -> Result<(), DriveError> {
        let list: Vec<Value> = cookies.iter().map(write).collect();
        match self.ask_of_cookies("set", json!({ "cookies": list })).await {
            Err(DriveError::Refused { .. }) => {}
            put => return put.map(|_| ()),
        }
        // One bad cookie spoils all the others that come with it.
        for cookie in list {
            match self
                .ask_of_cookies("set", json!({ "cookies": [cookie] }))
                .await
            {
                Err(DriveError::Refused { .. }) => {}
                put => {
                    put?;
                }
            }
        }
        Ok(())
    }

    pub async fn clear_cookies(&self) -> Result<(), DriveError> {
        self.ask_of_cookies("clear", json!({})).await.map(|_| ())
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
    told
}
