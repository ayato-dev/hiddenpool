//! What agents have done: the lines of the journal and the window about one of them.

use std::rc::Rc;

use gpui_kit::{
    App, Context, IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window, div,
};
use hp_domain::agent::JournalEntry;
use hp_domain::command::agents::AgentJournal;
use hp_ui::components::Callback;
use hp_ui::components::form::{FormGroup, FormRow};
use hp_ui::{TextRole, TextStyled as _};
use serde_json::Value;

use super::words;
use crate::ui::exchange::{self, Reading, Reads};
use crate::ui::{Ui, card, format, i18n};

/// As many are read at once.
const PAGE: u32 = 100;

/// The entries that have been read so far, the latest first.
pub struct Journal {
    pub entries: Vec<JournalEntry>,
    pub has_more: bool,
    reads: Reads,
    /// The person has asked for earlier ones while something else was being read.
    wants_older: bool,
}

impl Default for Journal {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            has_more: false,
            reads: Reads::of("journal of agents"),
            wants_older: false,
        }
    }
}

impl Journal {
    pub fn reading(&self) -> &Reading {
        self.reads.reading()
    }

    /// Reads the latest ones again. Older ones that are on the screen stay.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.read(None, cx);
    }

    pub fn read_older(&mut self, cx: &mut Context<Self>) {
        self.wants_older = self.reads.is_under_way();
        let last = self.entries.last().map(|entry| entry.id);
        if last.is_some() {
            self.read(last, cx);
        }
    }

    /// Reads what was wanted while something else was being read: the earlier entries, and the
    /// latest ones after them.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.wants_older) {
            self.read_older(cx);
        }
        self.refresh(cx);
    }

    fn read(&mut self, before: Option<i64>, cx: &mut Context<Self>) {
        let request = AgentJournal {
            agent_id: None,
            before,
            limit: PAGE,
        };
        exchange::read(
            self,
            |this| &mut this.reads,
            |_, cx| Ui::global(cx).core.call(request),
            move |this, entries, cx| {
                if let Some(entries) = entries {
                    this.take(before.is_some(), entries);
                }
                cx.notify();
            },
            Self::read_again,
            cx,
        );
    }

    fn take(&mut self, is_older: bool, entries: Vec<JournalEntry>) {
        let is_full = entries.len() == PAGE as usize;
        if is_older {
            self.entries.extend(entries);
            self.has_more = is_full;
            return;
        }
        let first = entries.last().map(|entry| entry.id);
        match first {
            // Those before the answer are still what they were.
            Some(first) if is_full && self.entries.iter().any(|entry| entry.id == first) => {
                self.entries.retain(|entry| entry.id < first);
                self.entries.splice(..0, entries);
            }
            _ => {
                self.entries = entries;
                self.has_more = is_full;
            }
        }
    }
}

/// Who and where: "Claude Code, Shop 1" and the site.
pub fn about(entry: &JournalEntry, cx: &App) -> SharedString {
    let profiles = words::profiles(&entry.profile_ids, cx);
    let site = entry.site.clone().map(SharedString::from);
    let parts = [Some(entry.agent.clone().into()), profiles, site];
    let parts: Vec<SharedString> = parts.into_iter().flatten().collect();
    parts.join(", ").into()
}

/// One entry in full.
pub struct Entry {
    pub entry: JournalEntry,
    pub close: Callback,
}

impl Render for Entry {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entry = &self.entry;
        let row = |key: &str, value: Option<SharedString>| {
            value.map(|value| FormRow::told(i18n::text(key, cx), value))
        };
        let outcome = words::failure(entry, cx);
        let outcome = outcome.unwrap_or_else(|| words::success(entry, cx));
        let seconds = i18n::number(usize::try_from(entry.took_ms / 1000).unwrap_or(0), cx);
        let took = i18n::text_with("agents.seconds", "count", &seconds, cx);
        let rows = [
            row("agents.agent", Some(entry.agent.clone().into())),
            row("agents.at", Some(format::moment(entry.at, cx))),
            row("agents.result", Some(outcome)),
            row("section.profiles", words::profiles(&entry.profile_ids, cx)),
            row("agents.site", entry.site.clone().map(Into::into)),
            row("agents.took", (entry.took_ms >= 1000).then_some(took)),
        ];
        let params = readable(&entry.params, |id| words::name_of(id, cx));
        let params = (!params.is_empty()).then(|| card::note(params, cx).text_role(TextRole::Mono));
        let title = card::title(words::does(&entry.command, cx));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(card::head(title, Rc::clone(&self.close), cx))
            .child(
                card::body("agent-entry")
                    .child(FormGroup::new(rows.into_iter().flatten()))
                    .children(params),
            )
            .child(card::end(cx))
    }
}

/// One field on a line, with names instead of ids. Cut ones stay as they are.
pub fn readable(params: &str, name_of: impl Fn(&str) -> Option<SharedString>) -> String {
    match serde_json::from_str(params) {
        Ok(Value::Object(mut fields)) => {
            fields.retain(|name, _| !["profile_id", "profile_ids"].contains(&name.as_str()));
            fields.values_mut().for_each(|value| name(value, &name_of));
            let shown = fields.iter().map(|(name, value)| match value {
                Value::String(text) => format!("{name}: {text}"),
                value => format!("{name}: {value}"),
            });
            shown.collect::<Vec<_>>().join("\n")
        }
        _ => params.to_owned(),
    }
}

/// Puts names in the place of the ids in it.
fn name(value: &mut Value, name_of: &impl Fn(&str) -> Option<SharedString>) {
    match value {
        Value::String(text) => {
            if let Some(name) = name_of(text) {
                *text = name.to_string();
            }
        }
        Value::Array(values) => values.iter_mut().for_each(|value| name(value, name_of)),
        Value::Object(fields) => fields.values_mut().for_each(|value| name(value, name_of)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::readable;

    #[test]
    fn parameters_are_read_line_by_line() {
        let params = r#"{"patch":{"route_id":"7"},"profile_id":"7","script":"a\nb","timeout_s":3}"#;
        let shown = readable(params, |id| (id == "7").then(|| "Office".into()));
        assert_eq!(
            shown,
            "patch: {\"route_id\":\"Office\"}\nscript: a\nb\ntimeout_s: 3"
        );
        assert_eq!(readable("{\"text\":\"abc…", |_| None), "{\"text\":\"abc…");
    }
}
