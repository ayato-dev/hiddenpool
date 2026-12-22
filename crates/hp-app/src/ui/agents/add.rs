//! The panel that lets an agent in: the person says which program it is in, and that is all.

use gpui_kit::{
    App, Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div, px,
};
use hp_domain::agent::AgentLevel;
use hp_domain::command::agents::AgentCreate;
use hp_domain::profile::AgentName;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::connect;
use super::programs::Program;
use crate::ui::core_link::send;
use crate::ui::{Ui, i18n};

pub struct Add;

impl Render for Add {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = tokens(cx).line.cell;
        let programs = Program::ALL.into_iter().enumerate().map(|(ix, program)| {
            let action = Action::new(
                IDS[ix],
                program.name(cx),
                ActionLook::Quiet,
                move |_, cx| let_in(program, cx),
            );
            div()
                .h(metrics::FORM_ROW)
                .border_b_1()
                .border_color(line)
                .child(action)
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex_none()
                    .px(metrics::CELL)
                    .py(px(22.))
                    .border_b_1()
                    .border_color(line)
                    .child(
                        div()
                            .text_role(TextRole::Panel)
                            .child(i18n::text("agents.add_title", cx)),
                    )
                    .child(
                        div()
                            .pt(px(6.))
                            .text_role(TextRole::Body)
                            .text_color(tokens(cx).text.secondary)
                            .child(i18n::text("agents.add_hint", cx)),
                    ),
            )
            .children(programs)
    }
}

/// For the tests and for screen readers.
const IDS: [&str; 6] = [
    "agent-claude-code",
    "agent-claude-desktop",
    "agent-cursor",
    "agent-vs-code",
    "agent-codex",
    "agent-other",
];

/// The agent is called after its program, with a number when there is one already.
fn let_in(program: Program, cx: &mut App) {
    let wanted = program.name(cx);
    let agents = &Ui::global(cx).agents.read(cx).list().agents;
    let is_taken = |name: &str| {
        let key = AgentName::new(name).map(|name| name.key());
        agents.iter().any(|agent| Ok(agent.name.key()) == key)
    };
    let numbered = (2..).map(|number| format!("{wanted} {number}"));
    let mut names = std::iter::once(wanted.to_string()).chain(numbered);
    let free = names.find(|name| !is_taken(name));
    let Some(name) = free.and_then(|name| AgentName::new(&name).ok()) else {
        return;
    };
    let request = AgentCreate {
        name,
        level: AgentLevel::default(),
    };
    send(request, cx, |new, window, cx| {
        connect::show(&new, window, cx);
    });
}
