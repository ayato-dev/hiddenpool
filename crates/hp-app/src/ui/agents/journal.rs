//! What agents have done: the lines of the journal and the panel of one of them.

use gpui_kit::{
    App, Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use hp_domain::agent::JournalEntry;
use hp_domain::command::agents::AgentJournal;
use hp_ui::components::form::{FormRow, Value};
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::words;
use crate::ui::core_link::Turns;
use crate::ui::{Ui, format, i18n};

/// As many are read at once.
const PAGE: u32 = 100;

/// The entries that have been read so far, the latest first.
#[derive(Default)]
pub struct Journal {
    pub entries: Vec<JournalEntry>,
    pub has_more: bool,
    /// The first answer has come.
    pub is_read: bool,
    turns: Turns,
}

/// There is something new to show.
pub struct Read;

impl EventEmitter<Read> for Journal {}

impl Journal {
    /// Reads the latest ones again. Older ones that are on the screen stay.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.turns.begin() {
            self.read(None, cx);
        }
    }

    pub fn read_older(&mut self, cx: &mut Context<Self>) {
        let last = self.entries.last().map(|entry| entry.id);
        if last.is_some() && self.turns.begin() {
            self.read(last, cx);
        }
    }

    fn read(&mut self, before: Option<i64>, cx: &mut Context<Self>) {
        let request = AgentJournal {
            agent_id: None,
            before,
            limit: PAGE,
        };
        let answer = Ui::global(cx).core.call(request);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(entries) => this.take(before.is_some(), entries),
                    Err(error) => tracing::error!(%error, "cannot read the journal of agents"),
                }
                this.is_read = true;
                cx.emit(Read);
                cx.notify();
                if this.turns.end() {
                    this.refresh(cx);
                }
            });
        })
        .detach();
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

/// Who and where: "Claude Code, Shop 1, https://shop.example".
pub fn about(entry: &JournalEntry, cx: &App) -> SharedString {
    let profiles = words::profiles(&entry.profile_ids, cx);
    let site = entry.site.clone().map(SharedString::from);
    let parts = [Some(entry.agent.clone().into()), profiles, site];
    let parts: Vec<SharedString> = parts.into_iter().flatten().collect();
    parts.join(", ").into()
}

/// One entry in full.
pub struct Entry(pub JournalEntry);

impl Render for Entry {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let entry = &self.0;
        let row = |key: &str, value: Option<SharedString>| {
            value.map(|value| FormRow::new(i18n::text(key, cx)).child(Value::new(value)))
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
        div()
            .id("agent-entry")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .px(metrics::CELL)
                    .py(px(22.))
                    .border_b_1()
                    .border_color(t.line.cell)
                    .text_role(TextRole::Panel)
                    .child(words::does(&entry.command, cx)),
            )
            .children(rows.into_iter().flatten())
            .child(
                div()
                    .px(metrics::CELL)
                    .py(px(16.))
                    .text_role(TextRole::Mono)
                    .text_color(t.text.secondary)
                    .child(SharedString::from(readable(&entry.params))),
            )
    }
}

/// One field on a line. Cut ones stay as they are.
pub fn readable(params: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(params) {
        Ok(serde_json::Value::Object(fields)) => {
            let hidden = ["profile_id", "profile_ids"];
            let shown = fields
                .iter()
                .filter(|(name, _)| !hidden.contains(&name.as_str()));
            let shown = shown.map(|(name, value)| match value {
                serde_json::Value::String(text) => format!("{name}: {text}"),
                value => format!("{name}: {value}"),
            });
            shown.collect::<Vec<_>>().join("\n")
        }
        _ => params.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::readable;

    #[test]
    fn parameters_are_read_line_by_line() {
        let params = r#"{"profile_id":"1","script":"a\nb","timeout_s":3}"#;
        assert_eq!(readable(params), "script: a\nb\ntimeout_s: 3");
        assert_eq!(readable("{\"text\":\"abc…"), "{\"text\":\"abc…");
    }
}
