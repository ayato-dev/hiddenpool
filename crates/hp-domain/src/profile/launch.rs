use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use url::Url;

/// The version of the JSON form of [`LaunchOptions`].
pub const LAUNCH_SCHEMA: u32 = 1;
pub const MAX_START_PAGES: usize = 20;

/// Whether the browser starts with an automation channel (main document §6.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LaunchMode {
    #[default]
    Normal,
    Managed,
}

/// How the browser window opens and with what.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct LaunchOptions {
    /// `None`: the window follows the fingerprint (02 §9.1).
    pub window: Option<WindowSize>,
    pub startup: Startup,
    /// Every start shows another device of the same kind. What sites have saved stays.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub new_fingerprint: bool,
}

impl LaunchOptions {
    /// What somebody else has written may name more pages than a browser can open, or none.
    #[must_use]
    pub fn within_limits(mut self) -> Self {
        if let Startup::Pages(pages) = &mut self.startup {
            pages.truncate(MAX_START_PAGES);
            if pages.is_empty() {
                self.startup = Startup::NewTab;
            }
        }
        self
    }
}

/// In CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowSize {
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Startup {
    #[default]
    NewTab,
    RestoreLast,
    /// At most [`MAX_START_PAGES`].
    Pages(Vec<StartPage>),
}

/// An address the browser may open at the start: `http`, `https` or `about:blank`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(into = "String", try_from = "String")]
pub struct StartPage(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a start page is an http or https address")]
pub struct StartPageProblem;

impl StartPage {
    pub fn new(text: &str) -> Result<Self, StartPageProblem> {
        let url = Url::parse(text.trim()).map_err(|_| StartPageProblem)?;
        let allowed = match url.scheme() {
            "http" | "https" => url.has_host(),
            "about" => url.path() == "blank",
            _ => false,
        };
        if allowed {
            Ok(Self(url.into()))
        } else {
            Err(StartPageProblem)
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<StartPage> for String {
    fn from(page: StartPage) -> Self {
        page.0
    }
}

impl TryFrom<String> for StartPage {
    type Error = StartPageProblem;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(&text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strange_profile_opens_no_more_pages_than_ours() {
        let page = StartPage::new("https://a.example").unwrap();
        let opened = |count| {
            let startup = Startup::Pages(vec![page.clone(); count]);
            let options = LaunchOptions {
                startup,
                ..LaunchOptions::default()
            };
            options.within_limits().startup
        };
        assert_eq!(opened(0), Startup::NewTab);
        assert_eq!(opened(1), Startup::Pages(vec![page.clone()]));
        let most = vec![page.clone(); MAX_START_PAGES];
        assert_eq!(opened(1000), Startup::Pages(most));
    }
}
