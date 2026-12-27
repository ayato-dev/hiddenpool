//! The window that lets an agent in: the person presses the button of their program, and that is
//! all.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div, px,
};
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::icon_button::IconButton;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::connect::{self, Joined, Joining};
use super::programs;
use crate::connect::Program;
use crate::ui::{Ui, card, i18n};

pub struct Add {
    close: Callback,
    joined: Joined,
    /// Those on this computer come first.
    programs: Vec<(Program, bool)>,
    /// The program whose agent is being let in. Another press must not let in a second one.
    joining: Option<Program>,
}

/// For the tests and for screen readers: the button that does it all, and the one for those who
/// do it with their own hands.
fn ids(program: Program) -> (&'static str, &'static str) {
    match program {
        Program::Claude => ("join-claude", "copy-claude"),
        Program::Cursor => ("join-cursor", "copy-cursor"),
        Program::Codex => ("join-codex", "copy-codex"),
        Program::Antigravity => ("join-antigravity", "copy-antigravity"),
        Program::OpenCode => ("join-opencode", "copy-opencode"),
        Program::Hermes => ("join-hermes", "copy-hermes"),
        Program::OpenClaw => ("join-openclaw", "copy-openclaw"),
        Program::Other => ("join-other", "copy-other"),
    }
}

impl Add {
    pub fn new(close: Callback, joined: Joined, cx: &App) -> Self {
        let places = &Ui::global(cx).places;
        let known = Program::ALL.map(|program| (program, program.is_here(places)));
        let (mut programs, others): (Vec<_>, Vec<_>) =
            known.into_iter().partition(|(_, is_here)| *is_here);
        programs.extend(others);
        Self {
            close,
            joined,
            programs,
            joining: None,
        }
    }

    fn join(
        &mut self,
        program: Program,
        join: fn(Program, &mut App) -> Joining,
        cx: &mut Context<Self>,
    ) {
        if self.joining.is_some() {
            return;
        }
        self.joining = Some(program);
        cx.notify();
        let joining = join(program, cx);
        cx.spawn(async move |this, cx| {
            let joined = joining.await;
            // The window may be closed by now, and the agent is in all the same.
            let _ = this.update(cx, |this, cx| {
                this.joining = None;
                cx.notify();
                if let Some(id) = joined {
                    (this.joined)(id, cx);
                }
            });
        })
        .detach();
    }

    fn row(&self, program: Program, is_here: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let (join_id, copy_id) = ids(program);
        let is_known = connect::known(program, cx).is_some();
        let about = match (program, is_here, is_known) {
            (Program::Other, _, _) => "agents.about_other",
            (_, true, true) => "agents.joined",
            (_, true, false) => "agents.here",
            (_, false, _) => "agents.not_here",
        };
        let by_hand = i18n::text("agents.by_hand", cx);
        let this = cx.entity();
        let copy = {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.join(program, connect::by_hand, cx));
            }
        };
        // As wide in every row, whatever is written on it.
        let is_busy = self.joining == Some(program);
        let main = |button: Action| {
            let button = button.small().wide().busy(is_busy);
            div().flex().w(px(180.)).child(button)
        };
        let buttons = if is_here {
            let label = if is_known {
                "agents.again"
            } else {
                "agents.join"
            };
            let look = if is_known {
                ActionLook::Nested
            } else {
                ActionLook::Main
            };
            let join = Action::new(join_id, i18n::text(label, cx), look, move |_, cx| {
                this.update(cx, |this, cx| this.join(program, connect::join, cx));
            });
            div()
                .child(
                    IconButton::new(copy_id, Icon::Copy, by_hand, copy)
                        .small()
                        .look(ActionLook::Nested),
                )
                .child(main(join))
        } else {
            let copy = Action::new(
                copy_id,
                i18n::text("agents.copy", cx),
                ActionLook::Nested,
                copy,
            );
            div().child(main(copy.icon(Icon::Copy)))
        };
        let words = div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_role(TextRole::BodyStrong)
                    .child(programs::name(program, cx)),
            )
            .child(
                div()
                    .text_role(TextRole::Small)
                    .text_color(t.text.tertiary)
                    .child(i18n::text(about, cx)),
            );
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(14.))
            .h(metrics::ROW)
            .px(metrics::FIELD_SPACE)
            .rounded(metrics::RADIUS_ROW)
            .bg(t.bg.field)
            .child(programs::picture(program, metrics::TILE))
            .child(words)
            .child(buttons.flex().flex_none().items_center().gap(px(8.)))
            .into_any_element()
    }
}

impl Render for Add {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let programs = self.programs.iter();
        let rows: Vec<AnyElement> = programs
            .map(|(program, is_here)| self.row(*program, *is_here, cx))
            .collect();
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
                            .flex_col()
                            .gap(metrics::LINE_SPACE)
                            .children(rows),
                    ),
            )
            .child(card::end(cx))
    }
}
