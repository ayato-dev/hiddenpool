//! A few members of a file of TOML. The comments of the person stay, and so does everything beside
//! them.

use serde_json::{Map, Value as Json};
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, TableLike, Value};

use super::{Unreadable, line_end};

/// The library ends every line in its own way.
fn change(
    text: &str,
    change: impl FnOnce(&mut Table) -> Result<(), Unreadable>,
) -> Result<String, Unreadable> {
    let mut whole: DocumentMut = text.replace("\r\n", "\n").parse().map_err(|_| Unreadable)?;
    change(whole.as_table_mut())?;
    Ok(whole.to_string().replace('\n', line_end(text)))
}

fn value_of(value: &Json) -> Value {
    match value {
        Json::Object(members) => {
            let members = members.iter().map(|(name, value)| (name, value_of(value)));
            Value::InlineTable(members.collect::<InlineTable>())
        }
        Json::Array(values) => Value::Array(values.iter().map(value_of).collect::<Array>()),
        Json::String(text) => text.into(),
        Json::Bool(is_so) => (*is_so).into(),
        Json::Number(_) | Json::Null => value.to_string().into(),
    }
}

/// A table of texts fits into a line, any other has lines of its own.
fn item_of(value: &Json) -> Item {
    match value {
        Json::Object(members) if !members.values().all(Json::is_string) => {
            let members = members.iter();
            let mut table: Table = members
                .map(|(name, value)| (name, item_of(value)))
                .collect();
            let is_implicit = table.iter().all(|(_, item)| item.is_table());
            table.set_implicit(is_implicit);
            Item::Table(table)
        }
        _ => Item::Value(value_of(value)),
    }
}

/// Whether two values say the same, however they are written.
fn is_same(one: &Value, other: &Value) -> bool {
    match (one, other) {
        (Value::Array(one), Value::Array(other)) => {
            one.len() == other.len()
                && one
                    .iter()
                    .zip(other)
                    .all(|(one, other)| is_same(one, other))
        }
        _ => one.as_str().is_some() && one.as_str() == other.as_str(),
    }
}

fn merge_into(table: &mut dyn TableLike, ours: &Map<String, Json>) -> Result<(), Unreadable> {
    for (name, value) in ours {
        let Some(known) = table.get_mut(name) else {
            table.insert(name, item_of(value));
            continue;
        };
        if let Json::Object(ours) = value {
            merge_into(known.as_table_like_mut().ok_or(Unreadable)?, ours)?;
            continue;
        }
        let known = known.as_value_mut().ok_or(Unreadable)?;
        let mut value = value_of(value);
        if !is_same(known, &value) {
            *value.decor_mut() = known.decor().clone();
            *known = value;
        }
    }
    Ok(())
}

/// Puts `ours` into the text, each in the place of the one with its name; the members of a table go
/// into the table that is there.
pub fn merge(text: &str, ours: &Map<String, Json>) -> Result<String, Unreadable> {
    change(text, |whole| merge_into(whole, ours))
}

/// What is written at the end of the `path`.
pub fn text_at(text: &str, path: &[&str]) -> Result<Option<String>, Unreadable> {
    let whole: DocumentMut = text.parse().map_err(|_| Unreadable)?;
    let mut path = path.iter();
    let found = path.try_fold(whole.as_item(), |inside, name| inside.get(name));
    Ok(found.map(|found| match found.as_str() {
        Some(text) => text.to_owned(),
        // A table alone does not tell of those inside it.
        None => DocumentMut::from(Table::from_iter([("it", found.clone())])).to_string(),
    }))
}

/// Takes out what is at the end of the `path`.
pub fn remove(text: &str, path: &[&str]) -> Result<String, Unreadable> {
    change(text, |whole| {
        let mut table: &mut dyn TableLike = whole;
        let Some((last, path)) = path.split_last() else {
            return Ok(());
        };
        for name in path {
            let inside = table.get_mut(name).and_then(Item::as_table_like_mut);
            let Some(inside) = inside else { return Ok(()) };
            table = inside;
        }
        table.remove(last);
        Ok(())
    })
}
