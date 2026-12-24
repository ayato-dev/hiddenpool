//! One entry in a file of JSON. Everything beside it stays as it was written, to the letter: the
//! order, the numbers and the spaces.

use std::fmt;

use serde::Deserialize;
use serde::de::{MapAccess, Visitor};
use serde_json::Value;
use serde_json::value::RawValue;

use super::Unreadable;

const STEP: &str = "  ";

/// The members of an object, each as it was written.
struct Members(Vec<(String, Box<RawValue>)>);

impl<'de> Deserialize<'de> for Members {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct All;
        impl<'de> Visitor<'de> for All {
            type Value = Members;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Members, A::Error> {
                let mut members = Vec::new();
                while let Some(member) = map.next_entry()? {
                    members.push(member);
                }
                Ok(Members(members))
            }
        }
        from.deserialize_map(All)
    }
}

/// Puts the `entry` at the end of the `path`, or takes out what is there. A file with comments is
/// not JSON, and nobody may lose them.
pub fn put(text: &str, path: &[&str], entry: Option<&Value>) -> Result<String, Unreadable> {
    let text = text.trim();
    let text = if text.is_empty() { "{}" } else { text };
    let mut new = put_at(text, path, entry, 0)?;
    new.push('\n');
    Ok(new)
}

fn put_at(
    text: &str,
    path: &[&str],
    entry: Option<&Value>,
    depth: usize,
) -> Result<String, Unreadable> {
    let Members(members) = serde_json::from_str(text).map_err(|_| Unreadable)?;
    let mut members: Vec<(String, String)> = members
        .into_iter()
        .map(|(name, value)| (name, value.get().to_owned()))
        .collect();
    let (name, rest) = path.split_first().ok_or(Unreadable)?;
    let at = members.iter().position(|(known, _)| known == name);
    let new = if rest.is_empty() {
        let inside = STEP.repeat(depth + 1);
        entry.map(|entry| format!("{entry:#}").replace('\n', &format!("\n{inside}")))
    } else {
        let known = at.map(|at| members[at].1.as_str());
        match (known, entry) {
            // There is nothing to take out.
            (None, None) => None,
            _ => Some(put_at(known.unwrap_or("{}"), rest, entry, depth + 1)?),
        }
    };
    match (at, new) {
        (Some(at), Some(new)) => members[at].1 = new,
        (Some(at), None) => {
            members.remove(at);
        }
        (None, Some(new)) => members.push(((*name).to_owned(), new)),
        (None, None) => {}
    }
    if members.is_empty() {
        return Ok("{}".to_owned());
    }
    let (inside, outside) = (STEP.repeat(depth + 1), STEP.repeat(depth));
    let lines = members
        .iter()
        .map(|(name, value)| format!("{inside}{}: {value}", Value::from(name.as_str())));
    let lines: Vec<String> = lines.collect();
    Ok(format!("{{\n{}\n{outside}}}", lines.join(",\n")))
}
