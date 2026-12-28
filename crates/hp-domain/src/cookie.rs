//! Cookies as people carry them around (06 §8): the JSON of extensions and other programs, and
//! `cookies.txt` of curl and wget.

use std::fmt::{self, Write as _};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Before a line of `cookies.txt` whose cookie scripts cannot see.
const HTTP_ONLY: &str = "#HttpOnly_";
/// Whatever is larger is told in milliseconds: as seconds it would be the year 5138.
const MILLISECONDS: f64 = 1e11;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// With a dot before it the cookie is for the sites below as well.
    pub domain: String,
    pub path: String,
    /// Unix seconds. `None`: it ends with the browser.
    pub expires: Option<i64>,
    pub http_only: bool,
    pub secure: bool,
    pub same_site: Option<SameSite>,
    /// `None`: it is the same whatever page it is asked for in.
    pub partition: Option<Partition>,
}

/// A frame inside other sites, such as a chat, has cookies of its own in each of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Partition {
    /// The site of the page: `https://example.com`.
    pub top_level_site: String,
    /// There is a third site between the two.
    #[serde(default)]
    pub has_cross_site_ancestor: bool,
}

/// A value is as good as a password: it never gets into a log.
impl fmt::Debug for Cookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Cookie({} of {})", self.name, self.domain)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum SameSite {
    Strict,
    Lax,
    None,
}

impl SameSite {
    fn read(word: &str) -> Option<Self> {
        match word.to_ascii_lowercase().as_str() {
            "strict" => Some(Self::Strict),
            "lax" => Some(Self::Lax),
            "none" | "no_restriction" => Some(Self::None),
            _ => None,
        }
    }
}

/// How cookies are written down.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CookieFormat {
    /// What extensions for cookies and other browsers of this kind read.
    #[default]
    Json,
    /// `cookies.txt`: one a line.
    Netscape,
}

impl CookieFormat {
    /// `cookies.txt` has no word for the page a cookie belongs to, and without it one would take the
    /// place of another.
    #[must_use]
    pub fn can_tell(self, cookie: &Cookie) -> bool {
        self == Self::Json || cookie.partition.is_none()
    }
}

/// What a text has turned out to be.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadCookies {
    pub cookies: Vec<Cookie>,
    /// How many entries make no sense.
    pub skipped: usize,
}

/// Reads any of the formats. Nothing comes out of a text that is none of them.
#[must_use]
pub fn parse_cookies(text: &str) -> ReadCookies {
    let text = text.trim_start_matches('\u{feff}').trim();
    match serde_json::from_str(text) {
        Ok(value) => from_json(value),
        Err(_) => from_lines(text),
    }
}

impl ReadCookies {
    fn add(&mut self, cookie: Option<Cookie>) {
        match cookie {
            Some(cookie) => self.cookies.push(cookie),
            None => self.skipped += 1,
        }
    }
}

fn from_json(value: Value) -> ReadCookies {
    let list = match value {
        Value::Array(list) => list,
        // Playwright keeps them beside other things.
        Value::Object(mut whole) => match whole.remove("cookies") {
            Some(Value::Array(list)) => list,
            _ => vec![Value::Object(whole)],
        },
        _ => Vec::new(),
    };
    let mut read = ReadCookies::default();
    for entry in &list {
        read.add(entry.as_object().and_then(from_object));
    }
    read
}

fn from_object(entry: &Map<String, Value>) -> Option<Cookie> {
    // Every program has its own way with capitals and underscores.
    let find = |names: &[&str]| {
        let same = |key: &str| {
            let key = key.replace('_', "").to_ascii_lowercase();
            names.contains(&key.as_str())
        };
        entry
            .iter()
            .find(|(key, value)| same(key) && !value.is_null())
            .map(|(_, value)| value)
    };
    let word = |names: &[&str]| find(names)?.as_str().map(str::to_owned);
    let flag = |names: &[&str]| find(names).is_some_and(|value| *value == json!(true));
    let of_url = || {
        let url = word(&["url"])?;
        let host = url.split_once("://").map_or(&*url, |(_, rest)| rest);
        let host = host.split(['/', ':', '?']).next()?;
        Some(host.to_owned())
    };
    let mut domain = word(&["domain", "host", "hostkey"]).or_else(of_url)?;
    if find(&["hostonly"]) == Some(&json!(false)) && !domain.starts_with('.') {
        domain.insert(0, '.');
    }
    let expires = find(&["expirationdate", "expires", "expiry"]).and_then(|value| match value {
        Value::String(text) => text.parse().ok(),
        value => value.as_f64(),
    });
    let partition = match find(&["partitionkey"]) {
        Some(Value::String(site)) => Some(Partition {
            top_level_site: site.clone(),
            has_cross_site_ancestor: flag(&["crhascrosssiteancestor"]),
        }),
        Some(told) => Some(Partition::deserialize(told).ok()?),
        None => None,
    };
    let is_of_session = flag(&["session"]);
    let cookie = Cookie {
        name: word(&["name"])?,
        value: match find(&["value"])? {
            Value::String(value) => value.clone(),
            other => other.to_string(),
        },
        domain,
        path: word(&["path"]).unwrap_or_else(|| "/".to_owned()),
        expires: expires.filter(|_| !is_of_session).and_then(moment),
        http_only: flag(&["httponly"]),
        secure: flag(&["secure"]),
        same_site: word(&["samesite"]).and_then(|word| SameSite::read(&word)),
        partition,
    };
    cookie.checked()
}

/// Zero and less mean the end of the browser.
#[allow(clippy::cast_possible_truncation, reason = "far within the range")]
fn moment(told: f64) -> Option<i64> {
    let seconds = if told > MILLISECONDS {
        told / 1000.
    } else {
        told
    };
    (1.0..MILLISECONDS)
        .contains(&seconds)
        .then_some(seconds as i64)
}

fn from_lines(text: &str) -> ReadCookies {
    let mut read = ReadCookies::default();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let http_only = line.strip_prefix(HTTP_ONLY);
        if line.trim().is_empty() || http_only.is_none() && line.starts_with('#') {
            continue;
        }
        read.add(from_line(http_only.unwrap_or(line), http_only.is_some()));
    }
    if read.cookies.is_empty() {
        // Not a line of it is a cookie: this is simply another text.
        read.skipped = 0;
    }
    read
}

fn from_line(line: &str, http_only: bool) -> Option<Cookie> {
    let mut parts: Vec<&str> = line.splitn(7, '\t').collect();
    if parts.len() < 6 {
        // Somebody has copied it from a page, and the tabs have become spaces.
        parts = line.split_whitespace().collect();
    }
    let (&[domain, with_below, path, secure, expires, name], rest) = parts.split_first_chunk()?;
    let is = |word: &str| word.eq_ignore_ascii_case("true");
    let is_flag = |word: &str| is(word) || word.eq_ignore_ascii_case("false");
    if !is_flag(with_below) || !is_flag(secure) {
        return None;
    }
    let dot = if is(with_below) && !domain.starts_with('.') {
        "."
    } else {
        ""
    };
    let cookie = Cookie {
        name: name.to_owned(),
        value: rest.join(" "),
        domain: format!("{dot}{domain}"),
        path: path.to_owned(),
        expires: moment(expires.parse().ok()?),
        http_only,
        secure: is(secure),
        same_site: None,
        partition: None,
    };
    cookie.checked()
}

impl Cookie {
    /// The host it belongs to, without the dot.
    #[must_use]
    pub fn site(&self) -> &str {
        self.domain.trim_start_matches('.')
    }

    /// Whether it belongs to one of the sites or to one below them. No sites mean all of them.
    #[must_use]
    pub fn is_of(&self, sites: &[String]) -> bool {
        let own = self.site();
        let is_of = |site: &String| {
            let site = site.trim_start_matches('.');
            let below = own.strip_suffix(site);
            below.is_some_and(|below| below.is_empty() || below.ends_with('.'))
        };
        sites.is_empty() || sites.iter().any(is_of)
    }

    fn checked(self) -> Option<Self> {
        let is_plain = |text: &str| !text.contains(|c: char| c.is_control());
        let site = self.site();
        let is_host = !site.is_empty() && !site.contains(|c: char| c.is_whitespace() || c == '/');
        let is_good = !(self.name.is_empty() && self.value.is_empty())
            && is_host
            && self.path.starts_with('/')
            && [&self.name, &self.value, &self.domain, &self.path]
                .iter()
                .all(|text| is_plain(text));
        is_good.then_some(self)
    }
}

/// Writes them down for another program.
#[must_use]
pub fn write_cookies(cookies: &[Cookie], format: CookieFormat) -> String {
    match format {
        CookieFormat::Json => {
            let list: Vec<Value> = cookies.iter().map(to_object).collect();
            serde_json::to_string_pretty(&list).unwrap_or_default()
        }
        CookieFormat::Netscape => {
            let mut text = "# Netscape HTTP Cookie File\n".to_owned();
            for cookie in cookies {
                let mark = if cookie.http_only { HTTP_ONLY } else { "" };
                let flag = |is_on| if is_on { "TRUE" } else { "FALSE" };
                // Writing into a text cannot fail.
                let _ = writeln!(
                    text,
                    "{mark}{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    cookie.domain,
                    flag(cookie.domain.starts_with('.')),
                    cookie.path,
                    flag(cookie.secure),
                    cookie.expires.unwrap_or(0),
                    cookie.name,
                    cookie.value,
                );
            }
            text
        }
    }
}

/// With the names of `EditThisCookie`, which others read as well.
fn to_object(cookie: &Cookie) -> Value {
    let same_site = match cookie.same_site {
        Some(SameSite::Strict) => "strict",
        Some(SameSite::Lax) => "lax",
        Some(SameSite::None) => "no_restriction",
        None => "unspecified",
    };
    let mut entry = json!({
        "domain": cookie.domain,
        "hostOnly": !cookie.domain.starts_with('.'),
        "httpOnly": cookie.http_only,
        "name": cookie.name,
        "path": cookie.path,
        "sameSite": same_site,
        "secure": cookie.secure,
        "session": cookie.expires.is_none(),
        "value": cookie.value,
    });
    if let Some(expires) = cookie.expires {
        entry["expirationDate"] = json!(expires);
    }
    if let Some(partition) = &cookie.partition {
        entry["partitionKey"] = json!(partition);
    }
    entry
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(name: &str, domain: &str) -> Cookie {
        Cookie {
            name: name.to_owned(),
            value: "v=1; x".replace("; ", "-"),
            domain: domain.to_owned(),
            path: "/".to_owned(),
            expires: Some(1_900_000_000),
            http_only: true,
            secure: true,
            same_site: Some(SameSite::None),
            partition: None,
        }
    }

    #[test]
    fn what_is_written_is_read_again() {
        let cookies = [cookie("a", ".example.com"), cookie("b", "example.com")];
        let mut in_a_frame = cookies.clone();
        in_a_frame[1].partition = Some(Partition {
            top_level_site: "https://shop.example".to_owned(),
            has_cross_site_ancestor: true,
        });
        let json = write_cookies(&in_a_frame, CookieFormat::Json);
        assert_eq!(parse_cookies(&json).cookies, in_a_frame);
        assert!(CookieFormat::Json.can_tell(&in_a_frame[1]));
        assert!(!CookieFormat::Netscape.can_tell(&in_a_frame[1]));
        let json = write_cookies(&cookies, CookieFormat::Json);
        assert_eq!(parse_cookies(&json).cookies, cookies);
        let mut plain = cookies;
        for cookie in &mut plain {
            // The old format does not know of it.
            cookie.same_site = None;
        }
        let lines = write_cookies(&plain, CookieFormat::Netscape);
        assert_eq!(parse_cookies(&lines).cookies, plain);
    }

    #[test]
    fn other_programs_have_their_own_words() {
        let text = r#"[
            { "name": "a", "value": "1", "domain": "example.com", "hostOnly": false,
              "expirationDate": 1900000000.5, "sameSite": "no_restriction", "secure": true },
            { "Name": "b", "Value": 7, "Host": "example.com", "expires": -1, "HttpOnly": true },
            { "name": "c", "value": "", "url": "https://shop.example.com:8443/x?y",
              "expiry": 1900000000000 },
            { "name": "d", "value": "1", "domain": ".x.com", "session": true, "expires": 5,
              "partitionKey": "https://a.example", "_crHasCrossSiteAncestor": true },
            { "name": "e", "value": "1", "domain": ".x.com", "partitionKey": 5 },
            { "value": "nameless" }, 5
        ]"#;
        let read = parse_cookies(text);
        assert_eq!(read.skipped, 3);
        let [a, b, c, d] = &read.cookies[..] else {
            unreachable_in_a_test()
        };
        assert_eq!(
            (&*a.domain, a.expires),
            (".example.com", Some(1_900_000_000))
        );
        assert_eq!((a.same_site, a.secure), (Some(SameSite::None), true));
        assert_eq!((&*b.value, b.expires, b.http_only), ("7", None, true));
        assert_eq!(
            (&*c.domain, c.expires),
            ("shop.example.com", Some(1_900_000_000))
        );
        assert_eq!(d.expires, None);
        let partition = d.partition.as_ref().unwrap();
        assert_eq!(partition.top_level_site, "https://a.example");
        assert!(partition.has_cross_site_ancestor && a.partition.is_none());
        // Playwright keeps them in an object; a single one may come without a list.
        let one = r#"{ "cookies": [{ "name": "a", "value": "1", "domain": "x.com" }] }"#;
        assert_eq!(parse_cookies(one).cookies.len(), 1);
        let one = r#"{ "name": "a", "value": "1", "domain": "x.com" }"#;
        assert_eq!(parse_cookies(one).cookies.len(), 1);
    }

    #[allow(clippy::panic, reason = "the test has failed")]
    fn unreachable_in_a_test() -> ! {
        panic!("not four cookies")
    }

    #[test]
    fn lines_with_tabs_and_with_spaces() {
        let text = "# Netscape HTTP Cookie File\r\n\r\n\
                    .example.com\tTRUE\t/\tTRUE\t1900000000\ta\t1 2\r\n\
                    #HttpOnly_example.com\tFALSE\t/x\tFALSE\t0\tb\t\r\n\
                    example.org TRUE / FALSE 1900000000 c 3\r\n\
                    what is this";
        let read = parse_cookies(text);
        assert_eq!(read.skipped, 1);
        let told: Vec<_> = read
            .cookies
            .iter()
            .map(|cookie| (&*cookie.domain, &*cookie.name, &*cookie.value))
            .collect();
        assert_eq!(
            told,
            [
                (".example.com", "a", "1 2"),
                ("example.com", "b", ""),
                (".example.org", "c", "3")
            ]
        );
        assert!(read.cookies[1].http_only && read.cookies[1].expires.is_none());
    }

    #[test]
    fn another_text_is_no_cookies() {
        for text in ["", "hello", "a=1; b=2", "5", "{}", "[]", "line\nline"] {
            assert!(parse_cookies(text).cookies.is_empty(), "{text}");
        }
        let bad = json!([{ "name": "a\n", "value": "1", "domain": "x.com" },
                         { "name": "a", "value": "1", "domain": "x.com/a b" }]);
        assert_eq!(parse_cookies(&bad.to_string()).skipped, 2);
    }

    #[test]
    fn a_site_has_everything_below_it() {
        let cookie = cookie("a", ".shop.example.com");
        let is_of = |site: &str| cookie.is_of(&[site.to_owned()]);
        assert!(is_of("example.com") && is_of("shop.example.com") && is_of(".example.com"));
        assert!(!is_of("ample.com") && !is_of("a.shop.example.com"));
        assert!(cookie.is_of(&[]));
        assert!(!format!("{cookie:?}").contains("v=1"));
    }
}
