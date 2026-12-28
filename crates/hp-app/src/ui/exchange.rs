//! What the pages with a list of the core have in common: how the list is read, what stands in
//! its place until then, and how the things in it are changed.

use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, AsyncApp, Context, IntoElement as _, Styled as _, Task, Window, div,
};
use hp_domain::command::{Command, Request};
use hp_domain::error::CommandError;
use hp_ui::Icon;
use hp_ui::components::empty_state::EmptyState;
use tokio::sync::Mutex;

use crate::ui::core_link::Turns;
use crate::ui::{Ui, i18n, window};

/// Whether a list can be shown.
#[derive(Default)]
pub enum Reading {
    #[default]
    First,
    Done,
    Failed {
        why: CommandError,
        /// The person has asked for one more try.
        is_tried_again: bool,
    },
}

impl Reading {
    /// What stands in the place of the rows while there is no answer. `failed` is the key of what
    /// to say when none has come, and `again` asks once more.
    pub fn instead(
        &self,
        failed: &str,
        again: impl Fn(&mut App) + 'static,
        cx: &App,
    ) -> Option<AnyElement> {
        match self {
            // The answer takes a moment; a flash of words would only distract.
            Self::First => Some(div().flex_1().into_any_element()),
            Self::Failed {
                why,
                is_tried_again,
            } => {
                let label = i18n::text("profiles.try_again", cx);
                let nothing = EmptyState::new(i18n::text(failed, cx), window::explain(why, cx));
                let nothing = nothing.action(Icon::Undo, label, move |window, cx| {
                    again(cx);
                    window.refresh();
                });
                Some(nothing.busy(*is_tried_again).into_any_element())
            }
            Self::Done => None,
        }
    }
}

/// The reads of a list, one after another.
pub struct Reads {
    /// What the log calls the list.
    what: &'static str,
    reading: Reading,
    turns: Turns,
    /// Something was learned after the present read had begun.
    has_learned: bool,
}

impl Reads {
    pub fn of(what: &'static str) -> Self {
        Self {
            what,
            reading: Reading::First,
            turns: Turns::default(),
            has_learned: false,
        }
    }

    pub fn reading(&self) -> &Reading {
        &self.reading
    }

    /// Whether a read is under way, which may know nothing of what is happening now.
    pub fn is_under_way(&self) -> bool {
        self.turns.is_busy()
    }

    /// Whether to read now.
    fn begin(&mut self) -> bool {
        let is_turn = self.turns.begin();
        if is_turn {
            self.has_learned = false;
        }
        if let Reading::Failed { is_tried_again, .. } = &mut self.reading {
            *is_tried_again = true;
        }
        is_turn
    }

    /// Call when an answer of the core goes into the list by itself. A read that is under way may
    /// be older, so it does not count.
    pub fn learn(&mut self) {
        self.has_learned = true;
    }

    /// The list to show from now on, if this answer has one.
    fn take<T>(&mut self, answer: Result<T, CommandError>) -> Option<T> {
        match answer {
            Ok(_) if self.has_learned => None,
            Ok(list) => {
                self.reading = Reading::Done;
                Some(list)
            }
            Err(error) => {
                tracing::error!(%error, what = self.what, "cannot read a list");
                self.reading = Reading::Failed {
                    why: error,
                    is_tried_again: false,
                };
                None
            }
        }
    }

    /// Call after a read. Whether to read once more.
    fn end(&mut self) -> bool {
        let is_wanted = self.turns.end();
        std::mem::take(&mut self.has_learned) || is_wanted
    }
}

/// Reads a list of `this`, or once more after the read that is under way. `ask` sends the request.
/// `take` comes after every answer, with nothing when the old list stays, and `again` is how the
/// next read begins.
pub fn read<S, T, A>(
    this: &mut S,
    reads: fn(&mut S) -> &mut Reads,
    ask: impl FnOnce(&S, &App) -> A,
    take: impl FnOnce(&mut S, Option<T>, &mut Context<S>) + 'static,
    again: fn(&mut S, &mut Context<S>),
    cx: &mut Context<S>,
) where
    S: 'static,
    T: 'static,
    A: Future<Output = Result<T, CommandError>> + 'static,
{
    if !reads(this).begin() {
        return;
    }
    let answer = ask(this, cx);
    cx.spawn(async move |this, cx| {
        let answer = answer.await;
        // Whoever has asked may be gone by now.
        let _ = this.update(cx, |this, cx| {
            let list = reads(this).take(answer);
            take(this, list, cx);
            if reads(this).end() {
                again(this, cx);
            }
        });
    })
    .detach();
}

/// Changes of the things in a store that are sent as a whole. Each is made to what the one before
/// has left: two that began with the same would undo one another.
#[derive(Default)]
pub struct Edits(Arc<Mutex<()>>);

impl Edits {
    /// `request` gets the store as it is when the turn comes; `None`: there is nothing to change.
    /// `learn` puts the answer into the store before the next change.
    ///
    /// With nobody before it the change is on its way when this returns: at the end of the program
    /// nothing of the window goes on afterwards.
    pub fn make<S, R>(
        &self,
        store: &S,
        request: impl FnOnce(&S) -> Option<R> + 'static,
        learn: impl FnOnce(&mut S, R::Output, &mut Context<S>) + 'static,
        cx: &Context<S>,
    ) -> Task<Result<(), CommandError>>
    where
        S: 'static,
        R: Request + Into<Command>,
    {
        let ask = |store: &S, cx: &App| Some(Ui::global(cx).core.call(request(store)?));
        let turns = Arc::clone(&self.0);
        let begun = match Arc::clone(&turns).try_lock_owned() {
            Ok(turn) => Ok((turn, ask(store, cx))),
            Err(_) => Err(ask),
        };
        cx.spawn(async move |this, cx| {
            let (_turn, asked) = match begun {
                Ok(begun) => begun,
                Err(ask) => {
                    let turn = turns.lock_owned().await;
                    // Whoever would hear of it may be gone by now.
                    let asked = this.update(cx, |this, cx| ask(this, cx));
                    (turn, asked.ok().flatten())
                }
            };
            let Some(answer) = asked else {
                return Ok(());
            };
            let answer = answer.await?;
            let _ = this.update(cx, |this, cx| learn(this, answer, cx));
            Ok(())
        })
    }
}

/// Waits for the answer to what `this` has asked for, and `take` puts it there. A refusal is told even
/// when `this` has gone meanwhile with its window.
pub fn hear<S, T>(
    answer: impl Future<Output = Result<T, CommandError>> + 'static,
    window: &Window,
    cx: &Context<S>,
    take: impl FnOnce(&mut S, Result<T, CommandError>, &mut Window, &mut Context<S>) + 'static,
) where
    S: 'static,
    T: 'static,
{
    cx.spawn_in(window, async move |this, cx| {
        let answer = answer.await;
        let refusal = answer.as_ref().err().cloned();
        let heard = this.update_in(cx, |this, window, cx| {
            take(this, answer, window, cx);
            cx.notify();
        });
        if let (Err(_), Some(error)) = (heard, refusal) {
            AsyncApp::update(cx, |cx| refuse(&error, cx));
        }
    })
    .detach();
}

/// Tells of a refusal that has no place of its own on the screen.
pub fn tell<T: 'static>(answer: Task<Result<T, CommandError>>, cx: &App) {
    cx.spawn(async move |cx| {
        if let Err(error) = answer.await {
            cx.update(|cx| refuse(&error, cx));
        }
    })
    .detach();
}

pub fn refuse(error: &CommandError, cx: &mut App) {
    let text = window::explain(error, cx);
    window::tell_error(&text, cx);
}

#[cfg(test)]
mod tests {
    use hp_domain::error::ErrorCode;

    use super::*;

    #[test]
    fn a_read_older_than_what_was_learned_does_not_count() {
        let mut reads = Reads::of("a list");
        assert!(reads.begin());
        reads.learn();
        assert_eq!(reads.take(Ok(1)), None);
        assert!(reads.end(), "it is read once more");
        assert!(reads.begin());
        assert_eq!(reads.take(Ok(2)), Some(2));
        assert!(!reads.end());
        // What was learned between two reads is in the next one.
        reads.learn();
        assert!(reads.begin());
        assert_eq!(reads.take(Ok(3)), Some(3));
    }

    #[test]
    fn a_failed_read_is_told_until_the_next_answer() {
        let mut reads = Reads::of("a list");
        assert!(matches!(reads.reading(), Reading::First));
        assert!(reads.begin());
        let failed = CommandError::new(ErrorCode::Timeout, []);
        assert_eq!(reads.take::<()>(Err(failed)), None);
        let is_tried_again = |reads: &Reads| match reads.reading() {
            Reading::Failed { is_tried_again, .. } => Some(*is_tried_again),
            _ => None,
        };
        assert_eq!(is_tried_again(&reads), Some(false));
        assert!(!reads.end() && reads.begin());
        assert_eq!(is_tried_again(&reads), Some(true));
        reads.take(Ok(()));
        assert!(matches!(reads.reading(), Reading::Done));
    }
}
