use std::collections::HashSet;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::text::{TextProblem, checked_name, text_key};

macro_rules! names {
    ($($(#[$meta:meta])* $name:ident, up to $max:literal $(, without $forbidden:literal)?;)+) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
        #[serde(into = "String", try_from = "String")]
        pub struct $name(String);

        impl $name {
            pub const MAX_CHARS: usize = $max;

            /// Spaces at both ends are dropped.
            pub fn new(text: &str) -> Result<Self, TextProblem> {
                checked_name(text, Self::MAX_CHARS, &[$($forbidden)?]).map(Self)
            }

            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// See [`text_key`].
            #[must_use]
            pub fn key(&self) -> String {
                text_key(&self.0)
            }

            /// With a number after it. A long name loses its end to make room.
            #[must_use]
            pub fn numbered(&self, number: usize) -> Self {
                let number = number.to_string();
                let room = Self::MAX_CHARS - number.len() - 1;
                let start: String = self.0.chars().take(room).collect();
                Self(format!("{} {number}", start.trim_end()))
            }

            /// The name with 1, 2 and so on after it, without end. Those whose [`Self::key`] is
            /// `taken` are left out, so a second batch goes on where the first one has ended.
            pub fn each_numbered(
                &self,
                taken: HashSet<String>,
            ) -> impl Iterator<Item = Self> + use<> {
                let name = self.clone();
                let numbered = (1..).map(move |number| name.numbered(number));
                numbered.filter(move |name| !taken.contains(&name.key()))
            }

            /// The name itself, or with 2, 3 and so on after it: the first one whose
            /// [`Self::key`] is not taken.
            #[must_use]
            pub fn unless_taken(&self, is_taken: impl Fn(&str) -> bool) -> Self {
                let numbered = (2..).map(|number| self.numbered(number));
                let mut names = std::iter::once(self.clone()).chain(numbered);
                // There are more numbers than names.
                names
                    .find(|name| !is_taken(&name.key()))
                    .unwrap_or_else(|| self.clone())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<$name> for String {
            fn from(name: $name) -> Self {
                name.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = TextProblem;

            fn try_from(text: String) -> Result<Self, Self::Error> {
                Self::new(&text)
            }
        }
    )+};
}

names! {
    /// Need not be unique.
    ProfileName, up to 100;
    /// Unique among the groups without regard to case.
    GroupName, up to 100;
    /// Unique among the stages without regard to case.
    StageName, up to 40;
    /// Unique among the presets without regard to case.
    PresetName, up to 100;
    /// Unique among the proxies without regard to case.
    RouteName, up to 100;
    /// Unique among the agents without regard to case.
    AgentName, up to 64;
    /// A comma separates tags where they are typed, so a tag cannot hold one.
    Tag, up to 32, without ',';
    /// Why an agent hands a profile over. It stands in a bar over every page.
    HandOverReason, up to 300;
}

/// Free text about a profile; may be empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(into = "String", try_from = "String")]
pub struct Note(String);

impl RouteName {
    /// A name somebody else has made up: cut to its length, without control characters.
    /// `None`: nothing is left of it.
    #[must_use]
    pub fn shortened(text: &str) -> Option<Self> {
        let text = text.chars().filter(|c| !c.is_control());
        Self::new(&text.take(Self::MAX_CHARS).collect::<String>()).ok()
    }
}

impl Note {
    pub const MAX_CHARS: usize = 4000;

    pub fn new(text: &str) -> Result<Self, TextProblem> {
        if text.chars().count() > Self::MAX_CHARS {
            return Err(TextProblem::TooLong(Self::MAX_CHARS));
        }
        Ok(Self(text.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<Note> for String {
    fn from(note: Note) -> Self {
        note.0
    }
}

impl TryFrom<String> for Note {
    type Error = TextProblem;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(&text)
    }
}
