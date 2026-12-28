//! A few members of a file of JSON. Everything beside them stays as it was written, to the letter:
//! the order, the numbers and the spaces. A file with comments is not JSON and is not changed:
//! nobody may lose them.

use std::fmt;
use std::ops::Range;

use serde::Deserialize;
use serde::de::{MapAccess, Visitor};
use serde_json::value::RawValue;
use serde_json::{Map, Value};

use super::{Unreadable, line_end};

/// The members of an object, each as it was written.
struct Written<'a>(Vec<(String, &'a RawValue)>);

impl<'de> Deserialize<'de> for Written<'de> {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct All;
        impl<'de> Visitor<'de> for All {
            type Value = Written<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut members = Vec::new();
                while let Some(member) = map.next_entry()? {
                    members.push(member);
                }
                Ok(Written(members))
            }
        }
        from.deserialize_map(All)
    }
}

/// Where a member stands in the text of its object.
struct Member {
    name: String,
    /// The space before its name.
    space: Range<usize>,
    value: Range<usize>,
}

struct Object {
    members: Vec<Member>,
    /// Between the brackets.
    inside: Range<usize>,
}

impl Object {
    fn read(text: &str) -> Result<Self, Unreadable> {
        let Written(written) = serde_json::from_str(text).map_err(|_| Unreadable)?;
        let open = text.find('{').ok_or(Unreadable)?;
        let close = text.rfind('}').ok_or(Unreadable)?;
        let mut end = open + 1;
        let member = |(name, value): (String, &RawValue)| {
            let value = value.get();
            let start = value.as_ptr().addr() - text.as_ptr().addr();
            // `, "name": ` stands between two values.
            let between = &text[end..start];
            let space = &between[..between.find('"').unwrap_or_default()];
            let after = space.find(',').map_or(0, |comma| comma + 1);
            let member = Member {
                name,
                space: end + after..end + space.len(),
                value: start..start + value.len(),
            };
            end = member.value.end;
            member
        };
        Ok(Self {
            members: written.into_iter().map(member).collect(),
            inside: open + 1..close,
        })
    }

    fn place_of(&self, name: &str) -> Option<usize> {
        self.members.iter().position(|member| member.name == name)
    }
}

/// How the file is laid out.
struct Layout<'a> {
    line_end: &'static str,
    step: &'a str,
}

/// `None`: the member stands in one line with something else.
fn indent(space: &str) -> Option<&str> {
    space.rsplit_once('\n').map(|(_, indent)| indent)
}

impl<'a> Layout<'a> {
    fn of(text: &'a str) -> Result<Self, Unreadable> {
        let object = Object::read(text)?;
        let first = object.members.first().map(|first| first.space.clone());
        let step = first.and_then(|space| indent(&text[space]));
        Ok(Self {
            line_end: line_end(text),
            step: step.filter(|step| !step.is_empty()).unwrap_or("  "),
        })
    }

    /// Takes as many lines as it needs, unless there is something else in the line of its name.
    fn write(&self, value: &Value, space: &str) -> String {
        let Some(indent) = indent(space) else {
            return value.to_string();
        };
        let text = format!("{value:#}");
        let lines = text.lines().map(|line| {
            let told = line.trim_start();
            let depth = (line.len() - told.len()) / 2;
            format!("{}{told}", self.step.repeat(depth))
        });
        let lines: Vec<String> = lines.collect();
        lines.join(&format!("{}{indent}", self.line_end))
    }

    /// `within`: how far the object itself stands from the edge, if it has a line of its own.
    fn merge(
        &self,
        text: &str,
        ours: &Map<String, Value>,
        within: Option<&str>,
    ) -> Result<String, Unreadable> {
        let object = Object::read(text)?;
        let mut new = String::new();
        let mut done = 0;
        for member in &object.members {
            let Some(value) = ours.get(&member.name) else {
                continue;
            };
            let space = &text[member.space.clone()];
            let theirs = &text[member.value.clone()];
            let is_same =
                || serde_json::from_str(theirs).is_ok_and(|theirs: Value| theirs == *value);
            let value = match value {
                Value::Object(ours) => self.merge(theirs, ours, indent(space))?,
                _ if is_same() => theirs.to_owned(),
                _ => self.write(value, space),
            };
            new.push_str(&text[done..member.value.start]);
            new.push_str(&value);
            done = member.value.end;
        }
        let missing = ours.iter();
        let mut missing = missing.filter(|(name, _)| object.place_of(name).is_none());
        let line = |(name, value): (&String, &Value), space: &str| {
            let name = Value::from(name.as_str());
            format!("{space}{name}: {}", self.write(value, space))
        };
        if let Some(last) = object.members.last() {
            new.push_str(&text[done..last.value.end]);
            for member in missing {
                new.push(',');
                new.push_str(&line(member, &text[last.space.clone()]));
            }
            new.push_str(&text[last.value.end..]);
        } else if let Some(first) = missing.next() {
            let edge = within.map(|within| format!("{}{within}", self.line_end));
            let edge = edge.unwrap_or_default();
            let step = if edge.is_empty() { "" } else { self.step };
            let space = format!("{edge}{step}");
            let lines = std::iter::once(first).chain(missing);
            let lines: Vec<String> = lines.map(|member| line(member, &space)).collect();
            new.push_str(&text[..object.inside.start]);
            new.push_str(&lines.join(","));
            new.push_str(&edge);
            new.push_str(&text[object.inside.end..]);
        } else {
            new.push_str(text);
        }
        Ok(new)
    }
}

/// Puts `ours` into the text, each in the place of the one with its name; the members of an object
/// go into the object that is there.
pub fn merge(text: &str, ours: &Map<String, Value>) -> Result<String, Unreadable> {
    let text = if text.trim().is_empty() { "{}\n" } else { text };
    Layout::of(text)?.merge(text, ours, Some(""))
}

/// What is written at the end of the `path`.
pub fn text_at(text: &str, path: &[&str]) -> Result<Option<String>, Unreadable> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let whole: Value = serde_json::from_str(text).map_err(|_| Unreadable)?;
    let mut path = path.iter();
    let found = path.try_fold(&whole, |inside, name| inside.get(name));
    Ok(found.map(|found| match found {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }))
}

/// Takes out what is at the end of the `path`, and whatever has held nothing else.
pub fn remove(text: &str, path: &[&str]) -> Result<String, Unreadable> {
    let Some((name, rest)) = path.split_first() else {
        return Ok(text.to_owned());
    };
    if text.trim().is_empty() {
        return Ok(text.to_owned());
    }
    let object = Object::read(text)?;
    let Some(at) = object.place_of(name) else {
        return Ok(text.to_owned());
    };
    let with =
        |place: Range<usize>, new: &str| [&text[..place.start], new, &text[place.end..]].concat();
    let value = object.members[at].value.clone();
    if !rest.is_empty() {
        let theirs = &text[value.clone()];
        let left = remove(theirs, rest)?;
        if left == theirs || !Object::read(&left)?.members.is_empty() {
            return Ok(with(value, &left));
        }
    }
    let before = at.checked_sub(1).map(|before| &object.members[before]);
    let place = match (before, object.members.get(at + 1)) {
        (Some(before), _) => before.value.end..value.end,
        (None, Some(after)) => object.inside.start..after.space.start,
        (None, None) => object.inside,
    };
    Ok(with(place, ""))
}
