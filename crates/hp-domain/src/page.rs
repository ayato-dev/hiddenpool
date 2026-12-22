//! Pages of open profiles and what can be done to them (06 §8).

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Not a name like `t3` or `e12`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a name like {1}1")]
pub struct ParseNameError(String, char);

/// A letter and a number: short enough for a model to repeat without a mistake.
macro_rules! short_name {
    ($(#[$meta:meta])* $name:ident, $letter:literal, $pattern:literal) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
            JsonSchema,
        )]
        #[serde(into = "String", try_from = "String")]
        #[schemars(inline)]
        pub struct $name(#[schemars(with = "String", regex(pattern = $pattern))] pub u32);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}{}", $letter, self.0)
            }
        }

        impl FromStr for $name {
            type Err = ParseNameError;

            fn from_str(name: &str) -> Result<Self, Self::Err> {
                let number = name.strip_prefix($letter).and_then(|number| number.parse().ok());
                number.map(Self).ok_or_else(|| ParseNameError(name.to_owned(), $letter))
            }
        }

        impl From<$name> for String {
            fn from(name: $name) -> Self {
                name.to_string()
            }
        }

        impl TryFrom<String> for $name {
            type Error = ParseNameError;

            fn try_from(name: String) -> Result<Self, Self::Error> {
                name.parse()
            }
        }
    };
}

short_name!(
    /// A tab: `t3`. The number is not used again while the browser runs.
    TabId,
    't',
    r"^t\d+$"
);
short_name!(
    /// An element of a snapshot: `e12`. The number is not used again in its tab.
    ElementId,
    'e',
    r"^e\d+$"
);

/// In pixels of the page, from the upper left corner of its window.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// What something is done to.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Element(ElementId),
    /// CSS; the first one that can be seen.
    Selector(String),
    Point(Point),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    #[default]
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Modifier {
    Alt,
    Control,
    Meta,
    Shift,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Travel {
    Back,
    Forward,
    Reload,
}

/// How much of a page is waited for.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Nothing: the new page has begun to arrive.
    Begun,
    /// Its text and its elements.
    Ready,
    /// Its pictures too.
    #[default]
    Loaded,
}

/// What to wait for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    Text(String),
    NoText(String),
    /// Something the selector finds can be seen.
    Seen(String),
    NotSeen(String),
    /// The address contains this.
    Address(String),
}

/// How far to scroll.
#[derive(Debug, Clone, PartialEq)]
pub enum Scroll {
    /// Until it can be seen.
    To(Target),
    /// In pixels: down and to the right.
    By {
        down: f64,
        right: f64,
    },
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DialogKind {
    Alert,
    Confirm,
    Prompt,
    BeforeUnload,
}

/// A question of the page that stops everything else in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Dialog {
    pub kind: DialogKind,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Tab {
    pub tab_id: TabId,
    pub title: String,
    pub url: String,
    /// In front of the others of its window.
    pub is_active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialog: Option<Dialog>,
}

/// An element as a person would call it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Named {
    pub role: String,
    pub name: String,
}

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:?}", self.role, self.name)
    }
}

/// What has come of an action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Outcome {
    /// What it was done to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Named>,
    pub url: String,
    /// Another page is open in the tab now: elements of the old one are gone.
    pub has_navigated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened_tab: Option<TabId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialog: Option<Dialog>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Snapshot {
    pub tab_id: TabId,
    pub url: String,
    pub title: String,
    /// One element on a line: its role, its name, its number and its state.
    pub elements: String,
    /// There is more on the page than `limit`.
    pub is_cut: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names_are_read_and_written() {
        assert_eq!("t3".parse(), Ok(TabId(3)));
        assert_eq!(serde_json::to_string(&ElementId(12)).unwrap(), "\"e12\"");
        for wrong in ["", "3", "t", "e3", "t-1", "t3 "] {
            assert!(wrong.parse::<TabId>().is_err(), "{wrong}");
        }
    }
}
