//! The window that lets an agent in: the person says which program it is in, and that is all.

use std::rc::Rc;

use gpui_kit::{
    App, Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div, px, relative,
};
use hp_domain::agent::AgentLevel;
use hp_domain::command::agents::AgentCreate;
use hp_domain::profile::AgentName;
use hp_ui::components::Callback;
use hp_ui::components::line_button::LineButton;
use hp_ui::metrics;

use super::connect;
use super::programs::Program;
use crate::ui::core_link::send;
use crate::ui::{Ui, card, i18n};

pub struct Add {
    pub close: Callback,
}

impl Render for Add {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let programs = Program::ALL.into_iter().enumerate().map(|(ix, program)| {
            let press = move |_: &mut Window, cx: &mut App| let_in(program, cx);
            let picture = program.picture(metrics::CONTROL_SMALL);
            div()
                .flex_none()
                // Two in a line.
                .w(relative(0.49))
                .child(LineButton::pick(IDS[ix], picture, program.name(cx), press))
        });
        let title = card::title(i18n::text("agents.add_title", cx));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(card::head(title, Rc::clone(&self.close), cx))
            .child(
                card::body("agent-programs")
                    .child(card::words(i18n::text("agents.add_hint", cx), cx).pb(px(10.)))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_between()
                            .gap_y(metrics::GAP)
                            .children(programs),
                    ),
            )
            .child(div().flex_none().h(px(22.)))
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
