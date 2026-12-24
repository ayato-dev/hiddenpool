//! One entry under `mcp_servers` in a file of YAML. The lines around it are not touched, so the
//! comments of the person stay.

use serde_json::Value;

use super::{ENTRY, Unreadable};

const TABLE: &str = "mcp_servers:";

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// A line that says something.
fn is_told(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty() && !line.starts_with('#')
}

/// The entry as lines; texts in the quotes of JSON are texts of YAML as well.
fn lines(entry: &Value, depth: usize, step: usize, into: &mut Vec<String>) {
    let Some(members) = entry.as_object() else {
        return;
    };
    for (name, value) in members {
        let before = " ".repeat(depth);
        if value.is_object() {
            into.push(format!("{before}{name}:"));
            lines(value, depth + step, step, into);
        } else {
            into.push(format!("{before}{name}: {value}"));
        }
    }
}

pub fn put(text: &str, entry: Option<&Value>) -> Result<String, Unreadable> {
    let mut all: Vec<String> = text.lines().map(str::to_owned).collect();
    // Tabs are not allowed there, and another way to write a table is not ours to change.
    if text.contains('\t') {
        return Err(Unreadable);
    }
    let table = all.iter().position(|line| line.starts_with(TABLE));
    let Some(table) = table else {
        if let Some(entry) = entry {
            if all.last().is_some_and(|line| !line.trim().is_empty()) {
                all.push(String::new());
            }
            all.push(TABLE.to_owned());
            all.push(format!("  {ENTRY}:"));
            lines(entry, 4, 2, &mut all);
        }
        return Ok(joined(&all));
    };
    let beside = all[table][TABLE.len()..].trim();
    let beside = beside.split('#').next().unwrap_or_default().trim();
    let beside_is_empty = beside == "{}";
    if !beside_is_empty && !beside.is_empty() {
        return Err(Unreadable);
    }
    // The table is this line, what is in it begins with the next one.
    let begin = table + 1;
    let after = &all[begin..];
    let end = after
        .iter()
        .position(|line| is_told(line) && indent(line) == 0)
        .map_or(all.len(), |end| begin + end);
    let inside = &all[begin..end];
    let step = inside.iter().find(|line| is_told(line));
    let step = step.map_or(2, |line| indent(line));
    let own = format!("{}{ENTRY}:", " ".repeat(step));
    if let Some(at) = inside.iter().position(|line| line.trim_end() == own) {
        let first = begin + at;
        let rest = all[first + 1..end].iter();
        let length = rest.take_while(|line| line.trim().is_empty() || indent(line) > step);
        let last = first + 1 + length.count();
        // The empty lines after it belong to the next one.
        let kept = all[first + 1..last].iter().rev();
        let kept = kept.take_while(|line| line.trim().is_empty()).count();
        all.drain(first..last - kept);
    }
    let mut new = Vec::new();
    if let Some(entry) = entry {
        new.push(own);
        lines(entry, step * 2, step, &mut new);
        if beside_is_empty {
            TABLE.clone_into(&mut all[table]);
        }
    } else {
        let rest = all[begin..].iter();
        let mut rest = rest.filter(|line| is_told(line));
        if rest.next().is_none_or(|line| indent(line) == 0) {
            all[table] = format!("{TABLE} {{}}");
        }
    }
    all.splice(begin..begin, new);
    Ok(joined(&all))
}

fn joined(lines: &[String]) -> String {
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}
