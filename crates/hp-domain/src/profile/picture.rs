use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::LabelColor;

/// The picture a person has chosen to know a profile by. Without one the program draws a beast
/// from the id of the profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Picture {
    pub shape: Shape,
    pub color: LabelColor,
}

/// What is on the picture: a beast in a mask, or a thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Cat,
    Sprout,
    Horns,
    Crown,
    Hare,
    Mail,
    Cart,
    Megaphone,
    Coin,
    Chat,
    Star,
    Heart,
    Bolt,
    Game,
    Music,
    Camera,
    House,
    Globe,
}

impl Shape {
    pub const ALL: [Self; 18] = [
        Self::Cat,
        Self::Sprout,
        Self::Horns,
        Self::Crown,
        Self::Hare,
        Self::Mail,
        Self::Cart,
        Self::Megaphone,
        Self::Coin,
        Self::Chat,
        Self::Star,
        Self::Heart,
        Self::Bolt,
        Self::Game,
        Self::Music,
        Self::Camera,
        Self::House,
        Self::Globe,
    ];
}
