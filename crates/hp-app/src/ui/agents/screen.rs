//! The page of agents: the switch for all of them, who may come in, and what they have done.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Pixels, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px, uniform_list,
};
use hp_domain::AgentId;
use hp_domain::agent::{AgentCard, Door, JournalEntry, PortProblem};
use hp_domain::command::agents::AgentJournalClear;
use hp_domain::command::settings::SettingsGeneralSet;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::banner::Banner;
use hp_ui::components::empty_state::EmptyState;
use hp_ui::components::list_row::{ListRow, RowState};
use hp_ui::components::switch::Switch;
use hp_ui::components::tile::Tile;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, TextRole, Tone, metrics};
use serde_json::json;

use super::add::Add;
use super::connect::Joined;
use super::details::{Details, ask_to_delete, last_seen};
use super::journal::{self, Entry, Journal};
use super::programs;
use super::store::{AgentsStore, Changed};
use super::words;
use crate::connect::Program;
use crate::ui::actions::is_delete;
use crate::ui::card::{OpensCards, card};
use crate::ui::confirm::{self, Question};
use crate::ui::core_link::send;
use crate::ui::list_page::{Cursor, Widths, has_keyboard, island, widest};
use crate::ui::page_head::page_head;
use crate::ui::section::Section;
use crate::ui::{Ui, format, i18n};

pub enum Opened {
    Add(Entity<Add>),
    Agent(Entity<Details>),
    Entry(Entity<Entry>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Agents,
    Journal,
}

/// The width of the only value in a row, in either view.
#[derive(Clone, Copy, Default)]
struct ColumnWidths {
    mode: Pixels,
    moment: Pixels,
}

pub struct AgentsScreen {
    store: Entity<AgentsStore>,
    journal: Entity<Journal>,
    view: View,
    cursor: Cursor,
    widths: Widths<ColumnWidths>,
    list: FocusHandle,
    opened: Option<Opened>,
    _subscriptions: [Subscription; 3],
}

/// Opens or closes the door for agents. `then` runs when it is so.
fn switch(is_on: bool, cx: &mut App, then: impl FnOnce(&mut Window, &mut App) + 'static) {
    let request = SettingsGeneralSet {
        db: Some(json!({ "mcp.enabled": is_on })),
        file: None,
    };
    send(request, cx, |_, window, cx| then(window, cx));
}

/// Whatever agents are doing is broken off, and nobody comes in any more.
pub fn stop_all(cx: &mut App) {
    if Ui::global(cx).agents.read(cx).is_open() {
        switch(false, cx, |window, cx| {
            let text = i18n::text("agents.stopped", cx);
            toast::show(ToastKind::Info, text, None, window, cx);
        });
    }
}

impl OpensCards for AgentsScreen {
    type Card = Opened;

    fn opened(&mut self) -> (&mut Option<Opened>, &FocusHandle) {
        (&mut self.opened, &self.list)
    }
}

impl AgentsScreen {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).agents.clone();
        let profiles = Ui::global(cx).profiles.clone();
        let journal = cx.new(|_| Journal::default());
        Self {
            _subscriptions: [
                cx.subscribe(&store, |this, _, _: &Changed, cx| {
                    if this.view == View::Journal {
                        this.journal.update(cx, Journal::refresh);
                    }
                    this.close_after_one_that_is_gone(cx);
                    this.begin_anew(cx);
                }),
                cx.observe(&profiles, |_, _, cx| cx.notify()),
                cx.observe(&journal, |this, _, cx| this.begin_anew(cx)),
            ],
            store,
            journal,
            view: View::Agents,
            cursor: Cursor::default(),
            widths: Widths::default(),
            list: cx.focus_handle().tab_stop(true),
            opened: None,
        }
    }

    #[cfg(all(test, feature = "test-support"))]
    pub fn journal(&self) -> &Entity<Journal> {
        &self.journal
    }

    /// Where the keyboard is at home on this page.
    pub fn home(&self) -> &FocusHandle {
        &self.list
    }

    pub fn show_add(&mut self, cx: &mut Context<Self>) {
        self.view = View::Agents;
        let this = cx.entity().downgrade();
        let joined: Joined = Rc::new(move |id, cx| {
            let _ = this.update(cx, |this, cx| this.show_joined(id, cx));
        });
        let close = Self::closer(cx);
        self.opened = Some(Opened::Add(cx.new(|cx| Add::new(close, joined, cx))));
        cx.notify();
    }

    fn show_agent(&mut self, id: AgentId, cx: &mut Context<Self>) {
        let close = Self::closer(cx);
        self.opened = Some(Opened::Agent(cx.new(|cx| Details::new(id, close, cx))));
        cx.notify();
    }

    /// The agent has just been connected: what is left to do, and what it may.
    fn show_joined(&mut self, id: AgentId, cx: &mut Context<Self>) {
        self.show_agent(id, cx);
        if let Some(Opened::Agent(details)) = &self.opened {
            details.update(cx, Details::has_joined);
        }
    }

    /// An agent that has been shown out leaves no empty window behind.
    fn close_after_one_that_is_gone(&mut self, cx: &App) {
        if let Some(Opened::Agent(details)) = &self.opened {
            let id = details.read(cx).id;
            if self.store.read(cx).agent(id).is_none() {
                self.opened = None;
            }
        }
    }

    fn show_entry(&mut self, entry: JournalEntry, cx: &mut Context<Self>) {
        let close = Self::closer(cx);
        self.opened = Some(Opened::Entry(cx.new(|_| Entry { entry, close })));
        cx.notify();
    }

    pub fn show_journal(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        self.view = if is_shown {
            View::Journal
        } else {
            View::Agents
        };
        self.opened = None;
        self.cursor = Cursor::default();
        if is_shown {
            self.journal.update(cx, Journal::refresh);
        }
        cx.notify();
    }

    /// A morning of an agent, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend_journal(&mut self, cx: &mut Context<Self>) {
        let profiles = Ui::global(cx).profiles.read(cx).lists().profiles.clone();
        let profile = profiles.first().map(|card| card.id);
        let now = hp_domain::Clock::now_ms(&hp_domain::SystemClock);
        let calls = [
            ("page_type", None, None),
            ("page_click", None, None),
            ("page_evaluate", Some("given"), None),
            ("page_navigate", None, Some("TIMEOUT")),
            ("profile_launch", None, None),
            (
                "profile_purge",
                Some("refused"),
                Some("CONFIRMATION_REQUIRED"),
            ),
            ("profile_create", None, None),
        ];
        let entries = calls
            .iter()
            .zip(0_i64..)
            .map(|((command, consent, error), ix)| {
                let of_a_page = command.starts_with("page_");
                json!({
                    "id": 100 - ix, "at": now - ix * 47_000, "agent": "Claude Code",
                    "command": command, "profile_ids": profile.into_iter().collect::<Vec<_>>(),
                    "site": of_a_page.then_some("https://shop.example"),
                    "params": "{\"ref\":\"e12\"}", "consent": consent, "error": error,
                    "took_ms": 900 + ix * 700,
                })
            });
        let entries: Vec<_> = entries.collect();
        self.view = View::Journal;
        self.opened = None;
        self.journal.update(cx, |journal, cx| {
            journal.entries = serde_json::from_value(json!(entries)).unwrap_or_default();
            cx.notify();
        });
        cx.notify();
    }

    fn count(&self, cx: &App) -> usize {
        match self.view {
            View::Agents => self.store.read(cx).list().agents.len(),
            View::Journal => self.journal.read(cx).entries.len(),
        }
    }

    /// The rows are not what they were.
    fn begin_anew(&mut self, cx: &mut Context<Self>) {
        self.cursor.stay_within(self.count(cx));
        self.widths.forget();
        cx.notify();
    }

    fn widths(&mut self, window: &Window, cx: &App) -> ColumnWidths {
        let (agents, journal) = (self.store.read(cx).list(), self.journal.read(cx));
        self.widths.get(cx, || {
            let modes = agents
                .agents
                .iter()
                .map(|agent| words::mode(&agent.rights, cx));
            let moments = journal
                .entries
                .iter()
                .map(|entry| format::moment(entry.at, cx));
            ColumnWidths {
                mode: widest(TextRole::Body, modes, window),
                moment: widest(TextRole::Body, moments, window),
            }
        })
    }

    fn open_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.cursor.row = ix;
        match self.view {
            View::Agents => {
                let agent = self.store.read(cx).list().agents.get(ix);
                if let Some(id) = agent.map(|agent| agent.id) {
                    self.show_agent(id, cx);
                }
            }
            View::Journal => {
                if let Some(entry) = self.journal.read(cx).entries.get(ix).cloned() {
                    self.show_entry(entry, cx);
                }
            }
        }
    }

    fn on_list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The button below the last entry has keys of its own.
        if !self.list.is_focused(window) {
            return;
        }
        match event.keystroke.key.as_str() {
            "enter" => self.open_row(self.cursor.row, cx),
            key if is_delete(key) && self.view == View::Agents => {
                let agent = self.store.read(cx).list().agents.get(self.cursor.row);
                if let Some(id) = agent.map(|agent| agent.id) {
                    ask_to_delete(id, window, cx);
                }
            }
            key => {
                if !self.cursor.follow(key, self.count(cx)) {
                    return;
                }
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// The switch for all agents, their journal and the way in for a new one.
    fn head(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let store = self.store.read(cx);
        let (is_open, is_empty) = (store.is_open(), store.list().agents.is_empty());
        let is_journal = self.view == View::Journal;
        let words = if is_open { "agents.on" } else { "agents.off" };
        let words = i18n::text(words, cx);
        let (add, journal) = (cx.entity(), cx.entity());
        let clear = (is_journal && self.count(cx) > 0).then(|| {
            let label = i18n::text("agents.clear", cx);
            Action::new("journal-clear", label, ActionLook::Raised, ask_to_clear)
        });
        let other = (!is_empty || is_journal).then(|| {
            let label = if is_journal {
                "agents.back"
            } else {
                "agents.journal"
            };
            let press = move |_: &mut Window, cx: &mut App| {
                journal.update(cx, |this, cx| this.show_journal(!is_journal, cx));
            };
            Action::new(
                "agents-journal",
                i18n::text(label, cx),
                ActionLook::Raised,
                press,
            )
        });
        let door = (!is_empty && !is_journal).then(|| {
            Switch::new("agents-switch", words.clone(), is_open, |is_on, _, cx| {
                switch(is_on, cx, |_, _| {});
            })
        });
        let label = i18n::text("agents.add", cx);
        let add = Action::new("add-agent", label, ActionLook::Main, move |_, cx| {
            add.update(cx, Self::show_add);
        });
        let about = (!is_empty).then_some(words);
        page_head(Section::Agents, about, cx)
            .children(door.map(|door| div().flex_none().px(px(8.)).child(door)))
            .children(clear)
            .children(other)
            .children((!is_journal).then(|| add.icon(Icon::Plus)))
    }

    /// Why agents cannot come in, though they may.
    fn problem(&self, cx: &App) -> Option<Banner> {
        let list = self.store.read(cx).list();
        let port = list.port;
        let key = match &list.door {
            Door::Open {
                problem: Some(problem),
            } => match problem {
                PortProblem::Taken => "agents.port_taken",
                PortProblem::Reserved => "agents.port_reserved",
                PortProblem::Other => "agents.port_other",
            },
            Door::Failed => "agents.door_failed",
            _ => return None,
        };
        let text = i18n::text_with(key, "port", &port.to_string(), cx);
        let next = port
            .checked_add(1)
            .filter(|port| *port >= 1024)
            .unwrap_or(47811);
        let change = Action::new(
            "agents-port",
            i18n::text("agents.other_port", cx),
            ActionLook::Raised,
            move |_, cx| {
                let request = SettingsGeneralSet {
                    db: Some(json!({ "mcp.port": next })),
                    file: None,
                };
                send(request, cx, |_, window, cx| {
                    let text = i18n::text("agents.port_changed", cx);
                    toast::show(ToastKind::Info, text, None, window, cx);
                });
            },
        );
        Some(Banner::new("agents-problem", text).child(change.small()))
    }

    fn agent_row(
        &self,
        ix: usize,
        card: &AgentCard,
        width: Pixels,
        state: RowState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = card.id;
        let open =
            matches!(&self.opened, Some(Opened::Agent(details)) if details.read(cx).id == id);
        let detail = last_seen(card, cx);
        Self::row(
            ix,
            id.to_string(),
            card.name.to_string(),
            programs::picture(Program::of(card.name.as_str()), metrics::TILE),
            RowState { open, ..state },
            cx,
        )
        .detail(detail)
        .told(width, words::mode(&card.rights, cx))
        .into_any_element()
    }

    fn entry_row(
        &self,
        ix: usize,
        entry: &JournalEntry,
        width: Pixels,
        state: RowState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = matches!(&self.opened, Some(Opened::Entry(shown)) if shown.read(cx).entry.id == entry.id);
        let failure = words::failure(entry, cx);
        let (icon, tone) = if failure.is_some() {
            (Icon::Alert, Tone::Rose)
        } else {
            (Icon::Check, Tone::Mint)
        };
        let about = journal::about(entry, cx);
        let failure = failure.map(|failure| format!("{about}: {failure}").into());
        let id = format!("entry-{}", entry.id);
        let does = words::does(&entry.command, cx).to_string();
        let sign = Tile::new(icon, tone).into_any_element();
        Self::row(ix, id, does, sign, RowState { open, ..state }, cx)
            .detail(about)
            .trouble(failure)
            .told(width, format::moment(entry.at, cx))
            .into_any_element()
    }

    fn row(
        ix: usize,
        id: String,
        name: String,
        picture: AnyElement,
        state: RowState,
        cx: &mut Context<Self>,
    ) -> ListRow {
        let this = cx.entity();
        let show = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                window.focus(&this.list, cx);
                this.open_row(ix, cx);
            });
        };
        let on_picture = show.clone();
        ListRow::new(
            id,
            name,
            picture,
            state,
            move |_, window, cx| show(window, cx),
            move |_, window, cx| on_picture(window, cx),
        )
    }

    /// Instead of a list without rows.
    fn nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        if self.view == View::Journal {
            let journal = self.journal.clone();
            let again = move |cx: &mut App| journal.update(cx, Journal::refresh);
            let reading = self.journal.read(cx).reading();
            let instead = reading.instead("agents.journal_failed", again, cx);
            return instead.unwrap_or_else(|| {
                EmptyState::new(i18n::text("agents.journal_empty", cx), "").into_any_element()
            });
        }
        let store = self.store.clone();
        let again = move |cx: &mut App| store.update(cx, AgentsStore::refresh);
        let reading = self.store.read(cx).reading();
        reading
            .instead("agents.failed", again, cx)
            .unwrap_or_else(|| {
                EmptyState::new(
                    i18n::text("empty.agents", cx),
                    i18n::text("empty.agents_hint", cx),
                )
                .action(Icon::Plus, i18n::text("agents.add", cx), move |_, cx| {
                    this.update(cx, Self::show_add);
                })
                .into_any_element()
            })
    }

    /// The way to the entries before those that are here. It stands in the list as a row.
    fn older(&self, cx: &App) -> AnyElement {
        let journal = self.journal.clone();
        let label = i18n::text("agents.older", cx);
        let press = move |_: &mut Window, cx: &mut App| journal.update(cx, Journal::read_older);
        let button = Action::new("journal-more", label, ActionLook::Quiet, press);
        div()
            .flex()
            .h(metrics::ROW)
            .items_center()
            .px(px(8.))
            .child(button.wide())
            .into_any_element()
    }

    fn rows(&self, widths: ColumnWidths, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let has_more = self.view == View::Journal && self.journal.read(cx).has_more;
        let count = self.count(cx);
        uniform_list(
            "agents",
            count + usize::from(has_more),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                let keyboard = has_keyboard(&this.list, window);
                range
                    .filter_map(|ix| {
                        let state = RowState {
                            under_cursor: keyboard && this.cursor.row == ix,
                            ..RowState::default()
                        };
                        if ix == count {
                            return Some(this.older(cx));
                        }
                        Some(match this.view {
                            View::Agents => {
                                let agent = this.store.read(cx).list().agents.get(ix)?.clone();
                                this.agent_row(ix, &agent, widths.mode, state, cx)
                            }
                            View::Journal => {
                                let entry = this.journal.read(cx).entries.get(ix)?.clone();
                                this.entry_row(ix, &entry, widths.moment, state, cx)
                            }
                        })
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.cursor.scroll)
        .size_full()
    }

    fn list(&self, widths: ColumnWidths, cx: &mut Context<Self>) -> impl IntoElement {
        let content = if self.count(cx) == 0 {
            self.nothing(cx)
        } else {
            let rows = self.rows(widths, cx);
            island(cx).child(rows).into_any_element()
        };
        div()
            .id("agent-list")
            .track_focus(&self.list)
            .role(Role::ListBox)
            .aria_label(i18n::text("section.agents", cx))
            .on_key_down(cx.listener(Self::on_list_key))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(content)
    }
}

fn ask_to_clear(window: &mut Window, cx: &mut App) {
    let question = Question {
        title: i18n::text("agents.clear_title", cx),
        text: i18n::text("agents.clear_text", cx),
        yes: i18n::text("agents.clear", cx),
    };
    let clear = |_: &mut Window, cx: &mut App| send(AgentJournalClear {}, cx, |_, _, _| {});
    confirm::ask(question, clear, window, cx);
}

impl Render for AgentsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let widths = self.widths(window, cx);
        let opened = self.opened.as_ref().map(|opened| {
            let (id, name, content) = match opened {
                Opened::Add(add) => (
                    "add-agent-card",
                    "agents.add",
                    add.clone().into_any_element(),
                ),
                Opened::Agent(details) => (
                    "agent-card",
                    "section.agents",
                    details.clone().into_any_element(),
                ),
                Opened::Entry(entry) => (
                    "agent-entry-card",
                    "agents.journal",
                    entry.clone().into_any_element(),
                ),
            };
            card(id, i18n::text(name, cx), content, Self::closer(cx))
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(metrics::GAP)
            .child(self.head(cx))
            .children(self.problem(cx))
            .child(self.list(widths, cx))
            .children(opened)
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

    use gpui_kit::TestAppContext;

    use super::*;
    use crate::ui::testing::Page;

    #[gpui_kit::test]
    fn the_button_below_the_journal_opens_no_entry(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        page.go_to(Section::Agents);
        let shell = page.shell();
        let screen = page.window.update(|_, cx| shell.read(cx).agents().clone());
        page.window.update(|window, cx| {
            screen.update(cx, |screen, cx| {
                screen.pretend_journal(cx);
                screen
                    .journal
                    .update(cx, |journal, _| journal.has_more = true);
                window.focus(&screen.list, cx);
            });
        });
        page.press("tab");
        page.tap("enter");
        page.window.update(|_, cx| {
            let screen = screen.read(cx);
            assert!(!screen.journal.read(cx).has_more, "nothing was pressed");
            assert!(screen.opened.is_none());
        });
    }

    #[gpui_kit::test]
    fn the_row_of_the_keyboard_stays_on_the_screen(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        page.go_to(Section::Agents);
        let shell = page.shell();
        let store = page.window.update(|_, cx| Ui::global(cx).agents.clone());
        let screen = page.window.update(|_, cx| {
            store.update(cx, |store, cx| {
                store.pretend(false, cx);
                let agent = store.list().agents[0].clone();
                for _ in 0..40 {
                    let id = AgentId::new();
                    store.learn(
                        AgentCard {
                            id,
                            ..agent.clone()
                        },
                        cx,
                    );
                }
            });
            shell.read(cx).agents().clone()
        });
        let place = |page: &mut Page| {
            page.window.run_until_parked();
            page.window.update(|_, cx| {
                let screen = screen.read(cx);
                let scroll = screen.cursor.scroll.0.borrow();
                (screen.cursor.row, -scroll.base_handle.offset().y)
            })
        };
        assert_eq!(place(&mut page), (0, px(0.)));
        page.key("end");
        let (cursor, above) = place(&mut page);
        assert!(
            cursor == 41 && above > metrics::ROW * 20.,
            "{cursor}, {above}"
        );
        // They are shown out, and the keyboard has a row all the same.
        page.window
            .update(|_, cx| store.update(cx, |store, cx| store.pretend(false, cx)));
        assert_eq!(place(&mut page).0, 1);
    }
}
