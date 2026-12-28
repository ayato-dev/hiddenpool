//! The search of profiles (07 §3.3): words that must all match, fields, exclusions and dates.

mod date;
pub mod edit;
mod parse;

use std::collections::HashMap;
use std::ops::Range;

use crate::extension::{ExtensionCard, ExtensionSet};
use crate::profile::{Group, ProfileCard, RunState, Stage, VersionId};
use crate::route::RouteCard;
use crate::text::search_key;
use crate::{ExtensionId, GroupId, RouteId, StageId};

use date::DateTest;

/// A parsed query. An empty one matches every profile.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfileQuery {
    terms: Vec<Term>,
}

#[derive(Debug, Clone, PartialEq)]
struct Term {
    excluded: bool,
    test: Test,
}

#[derive(Debug, Clone, PartialEq)]
enum Test {
    /// A word without a field.
    Anywhere(String),
    Text(TextField, Vec<TextTest>),
    Version(Vec<VersionTest>),
    State(Vec<RunState>),
    /// `true` for `pinned:yes`; both when the query names both.
    Pinned(Vec<bool>),
    Locked(Vec<bool>),
    Kind(Vec<crate::profile::ProfileKind>),
    Device(Vec<crate::identity::DeviceKind>),
    Date(DateField, Vec<DateTest>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextField {
    Name,
    Tag,
    Group,
    Stage,
    Note,
    Id,
    Engine,
    /// The name of the proxy.
    Route,
    /// The names of its extensions.
    Extension,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DateField {
    Created,
    Launched,
}

/// The texts inside are [`search_key`]s.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TextTest {
    Contains(String),
    Equals(String),
    Missing,
    Present,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum VersionTest {
    Text(TextTest),
    Compared(Comparison, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Comparison {
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

impl Comparison {
    fn holds(self, order: std::cmp::Ordering) -> bool {
        match self {
            Self::Less => order.is_lt(),
            Self::LessOrEqual => order.is_le(),
            Self::Greater => order.is_gt(),
            Self::GreaterOrEqual => order.is_ge(),
        }
    }
}

/// A query that cannot be understood, and where in the text the reason is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind}")]
pub struct QueryError {
    pub kind: QueryErrorKind,
    /// Bytes of the query text.
    pub at: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QueryErrorKind {
    #[error("unknown field `{field}`")]
    UnknownField {
        field: String,
        suggestion: Option<&'static str>,
    },
    #[error("field `{field}` has no value `{value}`")]
    BadValue {
        field: &'static str,
        value: String,
        allowed: &'static [&'static str],
    },
    #[error("`{0}` is not a date")]
    BadDate(String),
    #[error("a quote is not closed")]
    UnclosedQuote,
}

/// What a query looks at.
#[derive(Debug, Clone, Copy)]
pub struct Subject<'a> {
    pub card: &'a ProfileCard,
    pub state: RunState,
    pub names: &'a Names,
}

/// How the things are called that a profile only points to.
#[derive(Debug, Clone, Default)]
pub struct Names {
    pub groups: HashMap<GroupId, String>,
    pub stages: HashMap<StageId, String>,
    /// Those of the proxies; the direct way has none.
    pub routes: HashMap<RouteId, String>,
    /// An extension has one in every language of its author.
    pub extensions: HashMap<ExtensionId, Vec<String>>,
    pub sets: Vec<ExtensionSet>,
}

impl Names {
    #[must_use]
    pub fn new<'a>(
        groups: &[Group],
        stages: &[Stage],
        routes: &[RouteCard],
        extensions: impl IntoIterator<Item = &'a ExtensionCard>,
        sets: Vec<ExtensionSet>,
    ) -> Self {
        let groups = groups.iter().map(|it| (it.id, it.name.to_string()));
        let stages = stages.iter().map(|it| (it.id, it.name.to_string()));
        let routes = routes.iter().filter(|it| it.id != RouteId::DIRECT);
        let routes = routes.map(|it| (it.id, it.name.to_string()));
        let extensions = extensions.into_iter().map(|it| {
            let name = &it.description.name;
            let names = std::iter::once(&name.first).chain(name.others.values());
            (it.id, names.cloned().collect())
        });
        Self {
            groups: groups.collect(),
            stages: stages.collect(),
            routes: routes.collect(),
            extensions: extensions.collect(),
            sets,
        }
    }
}

/// The present moment, and how the clock on the wall goes.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub unix_ms: i64,
    /// How far it is ahead of UTC at a moment, which in summer is not the same as in winter.
    pub utc_offset_ms: fn(i64) -> i64,
}

impl ProfileQuery {
    pub fn parse(text: &str) -> Result<Self, QueryError> {
        parse::terms(text).map(|terms| Self { terms })
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    #[must_use]
    pub fn matches(&self, subject: &Subject<'_>, now: Now) -> bool {
        self.terms
            .iter()
            .all(|term| term.test.holds(subject, now) != term.excluded)
    }
}

impl Test {
    /// Of a locked profile only the name and the group are known: nothing else is true of it.
    fn is_known_of_locked(&self) -> bool {
        matches!(
            self,
            Self::Anywhere(_)
                | Self::Text(TextField::Name | TextField::Group | TextField::Id, _)
                | Self::State(_)
                | Self::Locked(_)
                | Self::Date(DateField::Created, _)
        )
    }

    fn holds(&self, subject: &Subject<'_>, now: Now) -> bool {
        let card = subject.card;
        if card.is_locked() && !self.is_known_of_locked() {
            return false;
        }
        match self {
            Self::Anywhere(word) => found_anywhere(word, subject),
            Self::Text(field, tests) => {
                let values = field.values(subject);
                tests.iter().any(|test| match test {
                    // Nobody remembers the middle of an id.
                    TextTest::Contains(start) if *field == TextField::Id => {
                        values.iter().any(|id| id.starts_with(start))
                    }
                    test => test.holds(&values),
                })
            }
            Self::Version(tests) => {
                let version = card.engine_version.as_ref().map(VersionId::as_str);
                tests.iter().any(|test| test.holds(version))
            }
            Self::State(states) => states.contains(&subject.state),
            Self::Pinned(wanted) => wanted.contains(&card.pinned),
            Self::Locked(wanted) => wanted.contains(&card.is_locked()),
            Self::Kind(kinds) => kinds.contains(&card.kind),
            Self::Device(kinds) => kinds.contains(&card.device),
            Self::Date(field, tests) => {
                let moment = match field {
                    DateField::Created => Some(card.created_at),
                    DateField::Launched => card.last_launch_at,
                };
                tests.iter().any(|test| test.holds(moment, now))
            }
        }
    }
}

/// A shorter beginning of an id is more likely a number from a name.
const SHORTEST_ID: usize = 4;

fn found_anywhere(word: &str, subject: &Subject<'_>) -> bool {
    [
        TextField::Name,
        TextField::Note,
        TextField::Tag,
        TextField::Stage,
        TextField::Group,
    ]
    .into_iter()
    .any(|field| {
        field
            .values(subject)
            .iter()
            .any(|value| search_key(value).contains(word))
    }) || (word.len() >= SHORTEST_ID && subject.card.id.to_string().starts_with(word))
}

impl TextField {
    /// Empty texts are left out: `note:none` finds the profiles without a note.
    fn values(self, subject: &Subject<'_>) -> Vec<String> {
        let Subject { card, names, .. } = subject;
        let one = |text: &str| vec![text.to_owned()];
        let some = |name: Option<&String>| name.cloned().into_iter().collect();
        let mut values = match self {
            Self::Name => one(card.name.as_str()),
            Self::Tag => card.tags.iter().map(ToString::to_string).collect(),
            Self::Group => some(card.group_id.and_then(|id| names.groups.get(&id))),
            Self::Stage => some(card.stage_id.and_then(|id| names.stages.get(&id))),
            Self::Note => one(card.note.as_str()),
            Self::Id => one(&card.id.to_string()),
            Self::Engine => one(card.engine.as_str()),
            Self::Route => some(names.routes.get(&card.route_id)),
            Self::Extension => {
                let all = card.extensions.all(&names.sets).into_iter();
                let all = all.filter_map(|id| names.extensions.get(&id));
                all.flatten().cloned().collect()
            }
        };
        values.retain(|value| !value.is_empty());
        values
    }
}

impl TextTest {
    fn holds(&self, values: &[String]) -> bool {
        match self {
            Self::Contains(part) => values.iter().any(|value| search_key(value).contains(part)),
            Self::Equals(whole) => values.iter().any(|value| search_key(value) == *whole),
            Self::Missing => values.is_empty(),
            Self::Present => !values.is_empty(),
        }
    }
}

impl VersionTest {
    fn holds(&self, version: Option<&str>) -> bool {
        match self {
            Self::Text(test) => test.holds(version.map(str::to_owned).as_slice()),
            Self::Compared(comparison, bound) => {
                version.is_some_and(|version| comparison.holds(compare_versions(version, bound)))
            }
        }
    }
}

/// Compares the numbers of two versions one by one, as far as `bound` goes: `159.0.8` is
/// neither below nor above `159`.
fn compare_versions(version: &str, bound: &str) -> std::cmp::Ordering {
    let numbers = |text: &str| -> Vec<u64> {
        text.split(|c: char| !c.is_ascii_digit())
            .filter_map(|part| part.parse().ok())
            .collect()
    };
    let bound = numbers(bound);
    let mut version = numbers(version);
    version.resize(bound.len(), 0);
    version.cmp(&bound)
}
