//! The agents as the core has them. Lives as long as the program.

use std::collections::HashSet;

use gpui_kit::{Context, EventEmitter, SystemNotification};
use hp_domain::agent::{AgentCard, Ask, Door, Rights};
use hp_domain::command::agents::{AgentList, AgentListOutput, AgentUpdate};
use hp_domain::{AgentId, AskId};

use super::words;
use crate::ui::core_link::CoreLink;
use crate::ui::profiles::exchange::{self, Edits, Reading, Reads};
use crate::ui::sounds::{self, Sound};
use crate::ui::{Ui, window};

pub struct AgentsStore {
    core: CoreLink,
    list: AgentListOutput,
    reads: Reads,
    edits: Edits,
    /// The questions the person has heard of.
    heard: HashSet<AskId>,
}

/// An agent, a question or the door is not what it was.
pub struct Changed;

impl EventEmitter<Changed> for AgentsStore {}

impl AgentsStore {
    pub fn new(core: CoreLink, cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            core,
            list: AgentListOutput {
                door: Door::Closed,
                port: 0,
                program: String::new(),
                data_dir: None,
                agents: Vec::new(),
                asks: Vec::new(),
            },
            reads: Reads::default(),
            edits: Edits::default(),
            heard: HashSet::new(),
        };
        store.refresh(cx);
        store
    }

    pub fn list(&self) -> &AgentListOutput {
        &self.list
    }

    pub fn agent(&self, id: AgentId) -> Option<&AgentCard> {
        self.list.agents.iter().find(|agent| agent.id == id)
    }

    pub fn is_open(&self) -> bool {
        matches!(self.list.door, Door::Open { .. })
    }

    pub fn reading(&self) -> &Reading {
        self.reads.reading()
    }

    /// Takes in an agent the core has just answered with, before the next reading: the window
    /// about a new one opens at once.
    pub fn learn(&mut self, card: AgentCard, cx: &mut Context<Self>) {
        let agents = &mut self.list.agents;
        match agents.iter_mut().find(|known| known.id == card.id) {
            Some(known) => *known = card,
            None => agents.push(card),
        }
        self.reads.learn();
        cx.emit(Changed);
        cx.notify();
    }

    /// Changes what an agent may do. `change` gets the rights the changes before this one have
    /// left.
    pub fn give(
        &self,
        id: AgentId,
        change: impl FnOnce(Rights) -> Rights + 'static,
        cx: &mut Context<Self>,
    ) {
        let request = move |this: &Self| {
            let rights = change(this.agent(id)?.rights.clone());
            Some(AgentUpdate {
                agent_id: id,
                name: None,
                rights: Some(rights),
                forget: None,
            })
        };
        exchange::tell(self.edits.make(request, Self::learn, cx), cx);
    }

    /// Reads everything again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.reads.begin() {
            return;
        }
        let answer = self.core.call(AgentList {});
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            // The store lives as long as the program; there is nobody to tell after its end.
            let _ = this.update(cx, |this, cx| {
                if let Some(list) = this.reads.take(answer, "agents") {
                    this.take(list, cx);
                }
                cx.emit(Changed);
                cx.notify();
                if this.reads.end() {
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn take(&mut self, list: AgentListOutput, cx: &mut Context<Self>) {
        let is_new = |ask: &&Ask| !self.heard.contains(&ask.id);
        if let Some(ask) = list.asks.iter().find(is_new) {
            call_the_person(ask, cx);
        }
        self.heard = list.asks.iter().map(|ask| ask.id).collect();
        self.list = list;
    }

    /// Two agents, a question and a taken port, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend(&mut self, has_question: bool, cx: &mut Context<Self>) {
        use serde_json::json;
        let lists = Ui::global(cx).profiles.read(cx).lists();
        let profiles: Vec<_> = lists.profiles.iter().take(2).map(|card| card.id).collect();
        let now = hp_domain::Clock::now_ms(&hp_domain::SystemClock);
        let (claude, cursor) = (AgentId::new(), AgentId::new());
        let ask = json!({
            "id": AskId::new(), "agent_id": claude, "agent": "Claude Code",
            "command": "page_evaluate", "profile_ids": &profiles[..profiles.len().min(1)],
            "site": "https://shop.example", "asked_at": now, "until": now + 240_000,
            "can_remember": true, "params": { "script":
                "const rows = document.querySelectorAll('.order');\n\
                 return [...rows].map((row) => row.innerText);" },
        });
        let list = json!({
            "door": { "state": "open" }, "port": 47811,
            "program": r"C:\Programs\HiddenPool\hiddenpool-console.exe",
            "agents": [
                { "id": claude, "name": "Claude Code", "rights": hp_domain::agent::Rights::default(), "hint": "a1F9",
                  "created_at": now - 9 * 86_400_000_i64, "last_used_at": now - 60_000,
                  "allowed": [{ "command": "profile_trash" },
                              { "command": "page_evaluate", "profile_id": profiles.last() }] },
                { "id": cursor, "name": "Cursor", "rights": hp_domain::agent::Rights::all(hp_domain::agent::Rule::Allow), "hint": "77bQ",
                  "created_at": now - 86_400_000 },
            ],
            "asks": if has_question { vec![ask] } else { Vec::new() },
        });
        if let Ok(list) = serde_json::from_value(list) {
            self.list = list;
        }
        cx.emit(Changed);
        cx.notify();
    }
}

/// An agent waits, and the person may be looking elsewhere.
fn call_the_person(ask: &Ask, cx: &mut Context<AgentsStore>) {
    sounds::play(Sound::Asks, cx);
    if Ui::global(cx).headless {
        return;
    }
    let (title, body) = (words::asks_title(ask, cx), words::asks_about(ask, cx));
    // Whoever is busy with something does not see the window. It is not brought to them.
    cx.defer(move |cx| {
        let sees_it = window::with_window(cx, |window, _| window.is_window_active());
        if sees_it != Some(true) {
            cx.show_system_notification(SystemNotification {
                tag: "agent-asks".into(),
                title,
                body,
                actions: Vec::new(),
            });
        }
    });
}
