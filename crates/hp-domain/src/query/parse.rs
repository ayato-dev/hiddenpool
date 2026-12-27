//! From the text of a query to its terms.

use std::ops::Range;

use super::date::{DateTest, split_comparison};
use super::{DateField, QueryError, QueryErrorKind, Term, Test, TextField, TextTest, VersionTest};
use crate::identity::DeviceKind;
use crate::profile::{ProfileKind, RunState};
use crate::text::search_key;

pub(super) struct Field {
    pub name: &'static str,
    /// Accepted as well as `name`; hints show `name`.
    synonyms: &'static [&'static str],
    pub kind: FieldKind,
}

#[derive(Clone, Copy)]
pub(super) enum FieldKind {
    Text(TextField),
    Version,
    State,
    Pinned,
    Locked,
    Kind,
    Device,
    Date(DateField),
}

impl FieldKind {
    pub(super) fn values(self) -> &'static [&'static str] {
        match self {
            Self::State => &["running", "stopped", "starting", "error"],
            Self::Pinned | Self::Locked => &["yes", "no"],
            Self::Kind => &["persistent", "disposable"],
            Self::Device => &["this", "windows", "mac", "linux", "android", "iphone"],
            Self::Text(_) | Self::Version | Self::Date(_) => &[],
        }
    }
}

pub(super) const FIELDS: &[Field] = &[
    text("name", &["имя"], TextField::Name),
    text("tag", &["тег"], TextField::Tag),
    text("group", &["группа"], TextField::Group),
    text("stage", &["этап"], TextField::Stage),
    other("pinned", &["закреплён"], FieldKind::Pinned),
    other("locked", &["закрыт"], FieldKind::Locked),
    text("note", &["заметка"], TextField::Note),
    text("id", &[], TextField::Id),
    text("proxy", &["прокси", "route"], TextField::Route),
    text("ext", &["расширение", "extension"], TextField::Extension),
    text("engine", &["движок", "браузер"], TextField::Engine),
    other("version", &["версия"], FieldKind::Version),
    other("state", &["состояние"], FieldKind::State),
    other("kind", &[], FieldKind::Kind),
    other("device", &["устройство"], FieldKind::Device),
    other("created", &["создан"], FieldKind::Date(DateField::Created)),
    other(
        "launched",
        &["запуск"],
        FieldKind::Date(DateField::Launched),
    ),
];

const fn text(name: &'static str, synonyms: &'static [&'static str], field: TextField) -> Field {
    other(name, synonyms, FieldKind::Text(field))
}

const fn other(name: &'static str, synonyms: &'static [&'static str], kind: FieldKind) -> Field {
    Field {
        name,
        synonyms,
        kind,
    }
}

pub(super) fn field(name: &str) -> Option<&'static Field> {
    let name = search_key(name);
    FIELDS.iter().find(|field| {
        field.name == name || field.synonyms.iter().any(|other| search_key(other) == name)
    })
}

/// One word of the query with its quotes taken off.
struct Word {
    /// Where it stands in the query, quotes and the leading `-` included.
    at: Range<usize>,
    excluded: bool,
    /// The part before the first `:` outside quotes, if there is one.
    field: Option<String>,
    /// The values after the colon, or the whole word; split at commas outside quotes when
    /// there is a field.
    values: Vec<String>,
}

pub(super) fn terms(text: &str) -> Result<Vec<Term>, QueryError> {
    words(text)?.iter().map(term).collect()
}

fn words(text: &str) -> Result<Vec<Word>, QueryError> {
    let mut words = Vec::new();
    let mut word: Option<Word> = None;
    let mut quote: Option<usize> = None;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let end = at + c.len_utf8();
        if quote.is_none() && c.is_whitespace() {
            words.extend(word.take());
            continue;
        }
        let current = word.get_or_insert_with(|| Word {
            at: at..end,
            excluded: false,
            field: None,
            values: vec![String::new()],
        });
        let starts = current.at.start == at;
        current.at.end = end;
        let bare = current.field.is_none();
        match c {
            // Two of them inside of quotes are one of the text.
            '"' if quote.is_some() && chars.next_if(|(_, next)| *next == '"').is_some() => {
                push(current, c);
            }
            '"' => quote = if quote.is_some() { None } else { Some(at) },
            _ if quote.is_some() => push(current, c),
            '-' if starts => current.excluded = true,
            ':' if bare && current.values.iter().any(|value| !value.is_empty()) => {
                current.field = current.values.pop();
                current.values = vec![String::new()];
            }
            ',' if !bare => current.values.push(String::new()),
            _ => push(current, c),
        }
    }
    if let Some(start) = quote {
        return Err(QueryError {
            kind: QueryErrorKind::UnclosedQuote,
            at: start..text.len(),
        });
    }
    words.extend(word);
    Ok(words)
}

fn push(word: &mut Word, c: char) {
    if let Some(value) = word.values.last_mut() {
        value.push(c);
    }
}

fn term(word: &Word) -> Result<Term, QueryError> {
    let fail = |kind| QueryError {
        kind,
        at: word.at.clone(),
    };
    let Some(name) = &word.field else {
        let word_key = search_key(&word.values.concat());
        return Ok(Term {
            // A lone `-` is the beginning of a word, it excludes nothing yet.
            excluded: word.excluded && !word_key.is_empty(),
            test: Test::Anywhere(word_key),
        });
    };
    let field = field(name).ok_or_else(|| {
        fail(QueryErrorKind::UnknownField {
            field: name.clone(),
            suggestion: closest_field(name),
        })
    })?;
    let typed = word.values.iter().filter(|value| !value.is_empty());
    let values: Vec<Value<'_>> = typed.map(|typed| Value::new(typed)).collect();
    if values.is_empty() {
        // `tag:` while the value is still being typed limits nothing.
        return Ok(Term {
            excluded: false,
            test: Test::Anywhere(String::new()),
        });
    }
    let test = match field.kind {
        FieldKind::Text(text) => Test::Text(
            text,
            values.iter().map(|value| text_test(&value.key)).collect(),
        ),
        FieldKind::Version => Test::Version(
            values
                .iter()
                .map(|value| version_test(&value.key))
                .collect(),
        ),
        FieldKind::State => Test::State(chosen(field, &values, state).map_err(fail)?),
        FieldKind::Pinned => Test::Pinned(chosen(field, &values, yes_or_no).map_err(fail)?),
        FieldKind::Locked => Test::Locked(chosen(field, &values, yes_or_no).map_err(fail)?),
        FieldKind::Kind => Test::Kind(chosen(field, &values, kind).map_err(fail)?),
        FieldKind::Device => Test::Device(chosen(field, &values, device).map_err(fail)?),
        FieldKind::Date(date) => Test::Date(
            date,
            values
                .iter()
                .map(|value| {
                    DateTest::parse(&value.key)
                        .ok_or_else(|| fail(QueryErrorKind::BadDate(value.typed.to_owned())))
                })
                .collect::<Result<_, _>>()?,
        ),
    };
    Ok(Term {
        excluded: word.excluded,
        test,
    })
}

/// One of the values of a field.
struct Value<'a> {
    /// Shown when it makes no sense.
    typed: &'a str,
    /// Its [`search_key`], by which everything is compared.
    key: String,
}

impl<'a> Value<'a> {
    fn new(typed: &'a str) -> Self {
        Self {
            typed,
            key: search_key(typed),
        }
    }
}

fn text_test(value: &str) -> TextTest {
    match (value, value.strip_prefix('=')) {
        (_, Some(whole)) => TextTest::Equals(whole.to_owned()),
        ("none", _) => TextTest::Missing,
        ("any", _) => TextTest::Present,
        _ => TextTest::Contains(value.to_owned()),
    }
}

fn version_test(value: &str) -> VersionTest {
    match split_comparison(value) {
        (Some(comparison), bound) => VersionTest::Compared(comparison, bound.to_owned()),
        (None, _) => VersionTest::Text(text_test(value)),
    }
}

fn chosen<T>(
    field: &Field,
    values: &[Value<'_>],
    parse: impl Fn(&str) -> Option<T>,
) -> Result<Vec<T>, QueryErrorKind> {
    values
        .iter()
        .map(|value| {
            parse(value.key.trim_start_matches('=')).ok_or_else(|| QueryErrorKind::BadValue {
                field: field.name,
                value: value.typed.to_owned(),
                allowed: field.kind.values(),
            })
        })
        .collect()
}

fn state(value: &str) -> Option<RunState> {
    Some(match value {
        "running" => RunState::Running,
        "stopped" => RunState::Stopped,
        "starting" => RunState::Starting,
        "error" => RunState::Error,
        _ => return None,
    })
}

fn yes_or_no(value: &str) -> Option<bool> {
    match value {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

fn kind(value: &str) -> Option<ProfileKind> {
    match value {
        "persistent" => Some(ProfileKind::Persistent),
        "disposable" => Some(ProfileKind::Disposable),
        _ => None,
    }
}

fn device(value: &str) -> Option<DeviceKind> {
    let names = FieldKind::Device.values();
    let ix = names.iter().position(|name| *name == value)?;
    DeviceKind::ALL.get(ix).copied()
}

/// The field a person most likely meant: at most two letters away.
fn closest_field(typed: &str) -> Option<&'static str> {
    let typed = search_key(typed);
    FIELDS
        .iter()
        .map(|field| {
            let distance = std::iter::once(&field.name)
                .chain(field.synonyms)
                .map(|name| strsim::damerau_levenshtein(&typed, &search_key(name)))
                .min()
                .unwrap_or(usize::MAX);
            (distance, field)
        })
        .filter(|(distance, field)| *distance <= 2 && *distance < field.name.chars().count())
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, field)| field.name)
}
