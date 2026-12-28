//! A few members of a file of YAML. Only their own lines change, so the comments of the person
//! stay. There are more ways to write a table in it than one below the other; those are not ours
//! to change.

use std::ops::Range;

use serde_json::{Map, Value};

use super::{Unreadable, line_end};

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// A line that says something.
fn is_told(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty() && !line.starts_with('#')
}

/// A line of a list. It may stand no deeper than the name of the list.
fn is_item(line: &str) -> bool {
    line.trim_start().starts_with("- ")
}

/// Where the text in quotes at the beginning ends; 0 without quotes.
fn end_of_quotes(text: &str) -> usize {
    let quotes = |first: &char| ['"', '\''].contains(first);
    let Some(quote) = text.chars().next().filter(quotes) else {
        return 0;
    };
    let mut is_escaped = false;
    for (at, letter) in text.char_indices().skip(1) {
        if is_escaped {
            is_escaped = false;
        } else if letter == '\\' && quote == '"' {
            is_escaped = true;
        } else if letter == quote {
            return at + 1;
        }
    }
    text.len()
}

/// The parts of the line `name: value # why`.
struct Told<'a> {
    name: &'a str,
    /// After the colon.
    begin: usize,
    value: Range<usize>,
}

impl<'a> Told<'a> {
    fn read(line: &'a str) -> Option<Self> {
        let is_end = |rest: &str| rest.chars().next().is_none_or(char::is_whitespace);
        let start = indent(line);
        let named = start + end_of_quotes(&line[start..]);
        let mut colons = line[named..].match_indices(':');
        let colon = colons.find(|(at, _)| is_end(&line[named + at + 1..]))?.0 + named;
        let begin = colon + 1;
        let rest = &line[begin..];
        let value = rest.trim_start();
        let value = if value.is_empty() || value.starts_with('#') {
            begin..begin
        } else {
            let start = begin + rest.len() - value.len();
            let quoted = end_of_quotes(value);
            let comment = value[quoted..].find(" #").map(|at| quoted + at);
            let value = value[..comment.unwrap_or(value.len())].trim_end();
            start..start + value.len()
        };
        Some(Self {
            name: line[start..colon].trim_end().trim_matches(['"', '\'']),
            begin,
            value,
        })
    }
}

/// The same line with another value. The comment stays.
fn with_value(line: &str, value: &str) -> String {
    let Some(told) = Told::read(line) else {
        return line.to_owned();
    };
    let rest = &line[told.value.end..];
    match (value.is_empty(), told.value.is_empty()) {
        (true, _) => format!("{}{rest}", &line[..told.begin]),
        (false, true) => format!("{} {value}{rest}", &line[..told.begin]),
        (false, false) => format!("{}{value}{rest}", &line[..told.value.start]),
    }
}

struct Lines {
    /// Each with its end.
    all: Vec<String>,
    line_end: &'static str,
    step: usize,
}

impl Lines {
    fn read(text: &str) -> Result<Self, Unreadable> {
        // Tabs are not allowed there.
        if text.contains('\t') {
            return Err(Unreadable);
        }
        let all: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
        let mut steps = all.iter().filter(|line| is_told(line));
        let step = steps.find_map(|line| Some(indent(line)).filter(|step| *step > 0));
        Ok(Self {
            all,
            line_end: line_end(text),
            step: step.unwrap_or(2),
        })
    }

    /// The lines that belong to the name in the line `at`.
    fn below(&self, at: usize) -> Range<usize> {
        let edge = indent(&self.all[at]);
        let mut end = at + 1;
        for (ix, line) in self.all.iter().enumerate().skip(at + 1) {
            let is_inside = indent(line) > edge || indent(line) == edge && is_item(line);
            if is_told(line) && !is_inside {
                break;
            }
            // Empty lines and comments at the end belong to the next name.
            if is_inside && !line.trim().is_empty() {
                end = ix + 1;
            }
        }
        at + 1..end
    }

    /// What is in the table under the name in the line `at`; without it, in the whole file.
    fn table(&self, at: Option<usize>) -> Result<Range<usize>, Unreadable> {
        let lines = at.map_or(0..self.all.len(), |at| self.below(at));
        let beside =
            at.and_then(|at| Told::read(&self.all[at]).map(|told| &self.all[at][told.value]));
        let is_table = beside.is_none_or(|beside| ["", "{}"].contains(&beside));
        let first = self.first(lines.clone()).unwrap_or_default();
        if !is_table || is_item(first) || first.trim_start().starts_with(['{', '[']) {
            return Err(Unreadable);
        }
        Ok(lines)
    }

    fn first(&self, lines: Range<usize>) -> Option<&str> {
        let mut told = self.all[lines].iter().filter(|line| is_told(line));
        told.next().map(String::as_str)
    }

    fn find(&self, lines: Range<usize>, name: &str) -> Option<usize> {
        let edge = indent(self.first(lines.clone())?);
        let mut lines =
            lines.filter(|at| is_told(&self.all[*at]) && indent(&self.all[*at]) == edge);
        lines.find(|at| Told::read(&self.all[*at]).is_some_and(|told| told.name == name))
    }

    fn merge(&mut self, at: Option<usize>, ours: &Map<String, Value>) -> Result<(), Unreadable> {
        let lines = self.table(at)?;
        let below = at.map_or(0, |at| indent(&self.all[at]) + self.step);
        let edge = self.first(lines).map_or(below, indent);
        let mut missing = Vec::new();
        for (name, value) in ours {
            let Some(line) = self.find(self.table(at)?, name) else {
                self.write(name, value, edge, &mut missing);
                continue;
            };
            if let Value::Object(ours) = value {
                self.table(Some(line))?;
                self.all[line] = with_value(&self.all[line], "");
                self.merge(Some(line), ours)?;
            } else {
                self.all.drain(self.below(line));
                self.all[line] = with_value(&self.all[line], &value.to_string());
            }
        }
        if missing.is_empty() {
            return Ok(());
        }
        // Into a table as its first ones, into the file as the last.
        let place = at.map_or(self.all.len(), |at| at + 1);
        if let Some(last) = place.checked_sub(1).map(|last| &mut self.all[last]) {
            if !last.ends_with('\n') {
                last.push_str(self.line_end);
            }
            if at.is_none() && !last.trim().is_empty() {
                missing.insert(0, self.line_end.to_owned());
            }
        }
        self.all.splice(place..place, missing);
        Ok(())
    }

    /// Texts in the quotes of JSON are texts of YAML as well.
    fn write(&self, name: &str, value: &Value, edge: usize, into: &mut Vec<String>) {
        let (before, end) = (" ".repeat(edge), self.line_end);
        if let Value::Object(members) = value {
            into.push(format!("{before}{name}:{end}"));
            for (name, value) in members {
                self.write(name, value, edge + self.step, into);
            }
        } else {
            into.push(format!("{before}{name}: {value}{end}"));
        }
    }

    /// The line of the last name of the `path`, and that of the name before it.
    fn place_of(&self, path: &[&str]) -> Result<Option<(Option<usize>, usize)>, Unreadable> {
        let (mut table, mut found) = (None, None);
        for name in path {
            table = found;
            found = self.find(self.table(table)?, name);
            if found.is_none() {
                break;
            }
        }
        Ok(found.map(|found| (table, found)))
    }

    fn remove(&mut self, path: &[&str]) -> Result<(), Unreadable> {
        let Some((table, found)) = self.place_of(path)? else {
            return Ok(());
        };
        self.all.drain(found..self.below(found).end);
        // A name with nothing below it is no table.
        if let Some(table) = table
            && self.first(self.below(table)).is_none()
        {
            self.all[table] = with_value(&self.all[table], "{}");
        }
        Ok(())
    }
}

/// Puts `ours` into the text, each in the place of the one with its name; the members of a table go
/// into the table that is there.
pub fn merge(text: &str, ours: &Map<String, Value>) -> Result<String, Unreadable> {
    let mut lines = Lines::read(text)?;
    lines.merge(None, ours)?;
    Ok(lines.all.concat())
}

/// What is written at the end of the `path`.
pub fn text_at(text: &str, path: &[&str]) -> Result<Option<String>, Unreadable> {
    let lines = Lines::read(text)?;
    let place = lines.place_of(path)?;
    Ok(place.map(|(_, found)| lines.all[found..lines.below(found).end].concat()))
}

/// Takes out what is at the end of the `path`.
pub fn remove(text: &str, path: &[&str]) -> Result<String, Unreadable> {
    let mut lines = Lines::read(text)?;
    lines.remove(path)?;
    Ok(lines.all.concat())
}
