//! Browser profiles, their groups and stages (main document §7): what they hold and the limits
//! of every field.

mod card;
mod launch;
mod names;
mod numbering;
mod picture;

pub use card::{
    EngineId, EngineIdError, Group, LabelColor, MAX_STAGES, MAX_TAGS, ProfileCard, ProfileKind,
    RunState, Seal, Stage, VersionId, VersionIdError,
};
pub use launch::{
    LAUNCH_SCHEMA, LaunchMode, LaunchOptions, MAX_START_PAGES, StartPage, StartPageProblem,
    Startup, WindowSize,
};
pub use names::{
    AgentName, GroupName, HandOverReason, Note, PresetName, ProfileName, RouteName, StageName, Tag,
};
pub use numbering::{number_of, numbered_names};
pub use picture::{Picture, Shape};
