use std::borrow::Cow;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{GroupName, LaunchMode, LaunchOptions, Note, Picture, ProfileName, StageName, Tag};
use crate::extension::Chosen;
use crate::id::{GroupId, ProfileId, RouteId, StageId};
use crate::identity::DeviceKind;

pub const MAX_TAGS: usize = 20;
pub const MAX_STAGES: usize = 20;

/// An engine by the name it has in the index of versions (02 §3.1). A new engine is a new
/// value, not a new type.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(into = "String", try_from = "String")]
pub struct EngineId(Cow<'static, str>);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("an engine id is 1 to 32 characters from a-z, 0-9 and -")]
pub struct EngineIdError;

impl EngineId {
    pub const ALIASMODE: Self = Self(Cow::Borrowed("aliasmode"));
    pub const CAMOUCAT: Self = Self(Cow::Borrowed("camoucat"));
    /// Not a browser, but it comes and is kept in the same way.
    pub const XRAY: Self = Self(Cow::Borrowed("xray"));
    pub const TOR: Self = Self(Cow::Borrowed("tor"));
    /// The driver that shows files in memory as a folder of Windows.
    pub const WINFSP: Self = Self(Cow::Borrowed("winfsp"));
    pub const ALL: [Self; 5] = [
        Self::ALIASMODE,
        Self::CAMOUCAT,
        Self::XRAY,
        Self::TOR,
        Self::WINFSP,
    ];

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for EngineId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<EngineId> for String {
    fn from(id: EngineId) -> Self {
        id.0.into_owned()
    }
}

impl TryFrom<String> for EngineId {
    type Error = EngineIdError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let valid = (1..=32).contains(&text.len())
            && text
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if valid {
            Ok(Self(Cow::Owned(text)))
        } else {
            Err(EngineIdError)
        }
    }
}

/// A version of an engine by the name it has in the index. It becomes the name of a folder with
/// programs in it, and whoever names one may be a stranger: it never leads out of its place.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(into = "String", try_from = "String")]
pub struct VersionId(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a version is 1 to 64 letters, digits, dots and hyphens, with no dot at its ends")]
pub struct VersionIdError;

impl VersionId {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for VersionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<VersionId> for String {
    fn from(id: VersionId) -> Self {
        id.0
    }
}

impl TryFrom<String> for VersionId {
    type Error = VersionIdError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let valid = (1..=64).contains(&text.len())
            // Windows drops a dot at the end, so two names would be one folder.
            && !text.starts_with('.')
            && !text.ends_with('.')
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
        valid.then_some(Self(text)).ok_or(VersionIdError)
    }
}

/// A card tells an empty text where there is no version. Whatever else is no version is none either:
/// one odd profile must not hide the others.
mod version_or_none {
    use serde::{Deserialize as _, Deserializer, Serialize as _, Serializer};

    use super::VersionId;

    #[allow(clippy::ref_option, reason = "serde asks for it")]
    pub fn serialize<S: Serializer>(id: &Option<VersionId>, into: S) -> Result<S::Ok, S::Error> {
        id.as_ref().map_or("", VersionId::as_str).serialize(into)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<VersionId>, D::Error> {
        Ok(String::deserialize(from)?.try_into().ok())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ProfileKind {
    #[default]
    Persistent,
    /// A new fingerprint and empty browser data on every start.
    Disposable,
}

/// The colours of groups and stages (07 §16.5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LabelColor {
    #[default]
    Gray,
    Green,
    Blue,
    Plum,
    Red,
    Orange,
    Yellow,
    Brown,
}

impl LabelColor {
    pub const ALL: [Self; 8] = [
        Self::Gray,
        Self::Green,
        Self::Blue,
        Self::Plum,
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Brown,
    ];

    /// The name in the database and in the keys of the texts.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gray => "gray",
            Self::Green => "green",
            Self::Blue => "blue",
            Self::Plum => "plum",
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Brown => "brown",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|color| color.as_str() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Group {
    pub id: GroupId,
    pub name: GroupName,
    pub color: LabelColor,
}

/// A stage in the life of an account, such as "Warming up" (07 §3.17).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Stage {
    pub id: StageId,
    pub name: StageName,
    pub color: LabelColor,
}

/// Everything stored about a profile except its fingerprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileCard {
    pub id: ProfileId,
    pub name: ProfileName,
    pub group_id: Option<GroupId>,
    pub stage_id: Option<StageId>,
    pub pinned: bool,
    /// In the order of the alphabet, at most [`MAX_TAGS`].
    pub tags: Vec<Tag>,
    pub note: Note,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    pub engine: EngineId,
    /// `None`: nobody may see it, or what stood there was no version. Such a profile goes on with
    /// the one new profiles get.
    #[serde(with = "version_or_none")]
    #[schemars(with = "String")]
    pub engine_version: Option<VersionId>,
    /// Which device sites see, out of its fingerprint.
    #[serde(default)]
    pub device: DeviceKind,
    pub route_id: RouteId,
    #[serde(default)]
    pub extensions: Chosen,
    pub kind: ProfileKind,
    pub launch_mode: LaunchMode,
    /// "Do not ask for this profile" in the question about a start without a proxy.
    pub skip_direct_prompt: bool,
    /// Nobody is told when its proxy, whichever it has, shows another address of the same country.
    #[serde(default)]
    pub ignores_new_address: bool,
    pub launch: LaunchOptions,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_launch_at: Option<i64>,
    pub last_stop_at: Option<i64>,
    /// Set while the profile is in the bin.
    pub deleted_at: Option<i64>,
    /// `None`: the profile has no password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seal: Option<Seal>,
}

/// What can be told of a profile with a password without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Seal {
    /// The password has not been given since the program was started. Of the card only the
    /// name, the group and the times are true then.
    pub is_locked: bool,
    /// Of its archive, in bytes.
    pub size: u64,
    pub sealed_at: i64,
}

impl ProfileCard {
    #[must_use]
    pub fn is_locked(&self) -> bool {
        self.seal.is_some_and(|seal| seal.is_locked)
    }

    /// Whether sites see another device at every start.
    #[must_use]
    pub fn has_new_fingerprint_each_time(&self) -> bool {
        self.kind == ProfileKind::Disposable || self.launch.new_fingerprint
    }

    /// Whether nothing of the profile may lie outside of its folder: it has a password or leaves
    /// nothing behind.
    #[must_use]
    pub fn is_private(&self) -> bool {
        self.seal.is_some() || self.kind == ProfileKind::Disposable
    }

    /// The card as somebody without the password sees it.
    #[must_use]
    pub fn concealed(&self) -> Self {
        Self {
            group_id: self.group_id,
            created_at: self.created_at,
            updated_at: self.updated_at,
            deleted_at: self.deleted_at,
            seal: self.seal,
            ..Self::blank(self.id, self.name.clone())
        }
    }

    /// A card with nothing on it but the name.
    #[must_use]
    pub fn blank(id: ProfileId, name: ProfileName) -> Self {
        Self {
            id,
            name,
            group_id: None,
            created_at: 0,
            updated_at: 0,
            deleted_at: None,
            seal: None,
            stage_id: None,
            pinned: false,
            tags: Vec::new(),
            note: Note::default(),
            picture: None,
            engine: EngineId::ALIASMODE,
            engine_version: None,
            device: DeviceKind::This,
            route_id: RouteId::DIRECT,
            extensions: Chosen::default(),
            kind: ProfileKind::Persistent,
            launch_mode: LaunchMode::Normal,
            skip_direct_prompt: false,
            ignores_new_address: false,
            launch: LaunchOptions::default(),
            last_launch_at: None,
            last_stop_at: None,
        }
    }
}

/// What a profile is doing, as far as search and sorting care.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    Error,
    Starting,
    Running,
    #[default]
    Stopped,
}
