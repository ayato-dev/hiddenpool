//! The sections of the program, the lines of the menu (07 §2.2).

use hp_ui::{Icon, Tone};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Profiles,
    Routes,
    Extensions,
    Engines,
    Agents,
    Settings,
}

impl Section {
    pub const ALL: [Self; 6] = [
        Self::Profiles,
        Self::Routes,
        Self::Extensions,
        Self::Engines,
        Self::Agents,
        Self::Settings,
    ];

    pub fn name_key(self) -> &'static str {
        match self {
            Self::Profiles => "section.profiles",
            Self::Routes => "section.routes",
            Self::Extensions => "section.extensions",
            Self::Engines => "section.engines",
            Self::Agents => "section.agents",
            Self::Settings => "section.settings",
        }
    }

    /// The icon and the colour the section is known by everywhere.
    pub fn sign(self) -> (Icon, Tone) {
        match self {
            Self::Profiles => (Icon::Users, Tone::Lilac),
            Self::Routes => (Icon::Globe, Tone::Mint),
            Self::Extensions => (Icon::Puzzle, Tone::Rose),
            Self::Engines => (Icon::Compass, Tone::Sky),
            Self::Agents => (Icon::Robot, Tone::Teal),
            Self::Settings => (Icon::Gear, Tone::Sand),
        }
    }
}
