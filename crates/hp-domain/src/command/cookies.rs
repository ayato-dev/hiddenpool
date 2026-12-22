//! Cookies of a profile (06 §8). A closed profile is opened aside for a moment, and nobody has
//! to see its browser for that. One that a person has opened keeps its cookies to itself until
//! it is closed.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{CommandMeta, Request};
use crate::cookie::{CookieFormat, SameSite};
use crate::id::ProfileId;

/// A browser may have to open first.
const WORK: CommandMeta = CommandMeta::immediate(false).slow();
const DANGER: CommandMeta = CommandMeta {
    dangerous: true,
    ..WORK
};

macro_rules! request {
    ($ty:ty, $name:literal, $meta:expr, $output:ty) => {
        impl Request for $ty {
            const NAME: &'static str = $name;
            const META: CommandMeta = $meta;
            type Output = $output;
        }
    };
}

/// Tells which cookies a profile has, without their values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CookieList {
    pub profile_id: ProfileId,
    /// Only those of these sites and of the ones below them, such as `example.com`. Empty: all.
    #[serde(default)]
    pub sites: Vec<String>,
}

/// A cookie without its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CookieAbout {
    pub name: String,
    pub domain: String,
    pub path: String,
    /// Unix seconds. Missing: it ends with the browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<i64>,
    pub http_only: bool,
    pub secure: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_site: Option<SameSite>,
}

request!(CookieList, "cookie_list", WORK, Vec<CookieAbout>);

/// Puts cookies into a profile: the JSON of an extension for cookies, or `cookies.txt`. Give
/// `text` or `path`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CookieImport {
    pub profile_id: ProfileId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A file of this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// First remove what the same sites have there now.
    #[serde(default)]
    pub replace: bool,
}

/// The text is as good as a password.
impl std::fmt::Debug for CookieImport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CookieImport")
            .field("profile_id", &self.profile_id)
            .field("path", &self.path)
            .field("replace", &self.replace)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CookieImportOutput {
    pub count: usize,
    /// Those that made no sense and those the browser did not take.
    pub skipped: usize,
}

request!(CookieImport, "cookie_import", WORK, CookieImportOutput);

/// Writes the cookies of a profile down with their values. Whoever has them is signed in where
/// the profile is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CookieExport {
    pub profile_id: ProfileId,
    /// Only those of these sites and of the ones below them. Empty: all.
    #[serde(default)]
    pub sites: Vec<String>,
    #[serde(default)]
    pub format: CookieFormat,
    /// The file to write. Missing: the answer has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CookieExportOutput {
    pub count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

request!(CookieExport, "cookie_export", DANGER, CookieExportOutput);

/// Removes cookies: the profile is signed out of these sites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CookieClear {
    pub profile_id: ProfileId,
    /// Only those of these sites and of the ones below them. Empty: all.
    #[serde(default)]
    pub sites: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CookieClearOutput {
    pub count: usize,
}

request!(CookieClear, "cookie_clear", DANGER, CookieClearOutput);
