//! The sections of the program, the cells of the top bar (07 §2.2).

use hp_ui::Icon;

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

    /// The settings stand apart at the right end of the bar, as an icon.
    pub fn icon(self) -> Option<Icon> {
        (self == Self::Settings).then_some(Icon::Gear)
    }
}
