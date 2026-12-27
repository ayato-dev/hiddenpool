//! The fields of a window whose texts the core keeps: each is saved when the person leaves it.

use gpui_kit::component::input::{AnyInputState, InputEvent};
use gpui_kit::{App, AsyncApp, Context, EventEmitter, SharedString, Subscription, Task, Window};
use hp_domain::error::CommandError;
use tokio_util::task::task_tracker::TaskTrackerToken;

use super::core_link::CoreLink;
use super::{Ui, exchange, window};

/// The program is about to end.
pub struct End;

/// Tells of the [`End`]. The core waits until everybody has heard of it and has sent what they have.
pub struct Ending {
    core: Option<TaskTrackerToken>,
}

impl EventEmitter<End> for Ending {}

impl Ending {
    pub fn new(core: &CoreLink) -> Self {
        Self {
            core: Some(core.hold()),
        }
    }

    /// Tells it once: afterwards nobody would listen to what is saved.
    pub fn tell(&mut self, cx: &mut Context<Self>) {
        if let Some(core) = self.core.take() {
            cx.emit(End);
            cx.defer(move |_| drop(core));
        }
    }
}

/// A window with such fields.
pub trait SavesFields: Sized + 'static {
    type Field: Copy + Eq + 'static;
    /// What is sent to the core.
    type Change: 'static;

    fn written(&mut self) -> &mut Written<Self::Field>;
    /// Whether what they are about is still there.
    fn is_there(&self, cx: &App) -> bool;
    /// What saving the field changes, or what is wrong with it.
    fn change_of(&self, field: Self::Field, cx: &App) -> Result<Self::Change, SharedString>;
    fn change(&self, change: Self::Change, cx: &mut App) -> Task<Result<(), CommandError>>;

    fn on_input(
        &mut self,
        field: Self::Field,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Blur | InputEvent::PressEnter { .. } => self.save(field, window, cx),
            InputEvent::Change => {
                if self.written().forgive(field) {
                    cx.notify();
                }
            }
            InputEvent::Focus => {}
        }
    }

    fn save(&mut self, field: Self::Field, window: &mut Window, cx: &mut Context<Self>) {
        if !self.written().new_ones(cx).contains(&field) {
            return;
        }
        match self.change_of(field, cx) {
            Ok(change) => self.send(field, change, window, cx),
            Err(problem) => {
                self.written().refuse(field, problem);
                cx.notify();
            }
        }
    }

    fn send(
        &mut self,
        field: Self::Field,
        change: Self::Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.written().send(field, cx);
        let answer = self.change(change, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let heard = this.update_in(cx, |this, window, cx| {
                let written = this.written();
                written.arrived(field, &text);
                match &answer {
                    Ok(()) => written.settle(field, &text, window, cx),
                    Err(error) => written.refuse(field, window::explain(error, cx)),
                }
                cx.notify();
            });
            // The person has closed the window and does not know that it is not saved.
            if let (Err(_), Err(error)) = (heard, answer) {
                AsyncApp::update(cx, |cx| exchange::refuse(&error, cx));
            }
        })
        .detach();
    }

    /// Saves what has been written when the fields go away with their window and when the program
    /// ends: nobody tells the one the person is typing in that it has been left.
    fn save_at_the_end(cx: &mut Context<Self>) -> [Subscription; 2] {
        let ending = Ui::global(cx).ending.clone();
        [
            cx.on_release(Self::save_the_rest),
            cx.subscribe(&ending, |this, _, _: &End, cx| this.save_the_rest(cx)),
        ]
    }

    /// What is wrong has nobody to correct it any more.
    fn save_the_rest(&mut self, cx: &mut App) {
        if !self.is_there(cx) {
            return;
        }
        let mut new = self.written().new_ones(cx);
        new.retain(|field| self.written().problem(*field).is_none());
        for field in new {
            if let Ok(change) = self.change_of(field, cx) {
                exchange::tell(self.change(change, cx), cx);
            }
        }
    }
}

struct Text<F> {
    at: F,
    field: AnyInputState,
    /// What the core has.
    kept: SharedString,
    /// What is on its way to the core.
    sent: Option<SharedString>,
}

impl<F> Text<F> {
    fn value(&self, cx: &App) -> SharedString {
        self.field.value(cx)
    }

    fn set(&self, text: SharedString, window: &mut Window, cx: &mut App) {
        if let Some(field) = self.field.as_input() {
            field.update(cx, |field, cx| field.set_value(text, window, cx));
        } else if let Some(field) = self.field.as_textarea() {
            field.update(cx, |field, cx| field.set_value(text, window, cx));
        }
    }
}

/// `F` names a field. Each follows the core until the person writes something else in it, and what
/// they have written stays there with what is wrong with it.
pub struct Written<F> {
    texts: Vec<Text<F>>,
    /// One for each field at most.
    problems: Vec<(F, SharedString)>,
}

impl<F: Copy + Eq> Written<F> {
    pub fn new(fields: impl IntoIterator<Item = (F, AnyInputState)>) -> Self {
        let mut written = Self {
            texts: Vec::new(),
            problems: Vec::new(),
        };
        for (at, field) in fields {
            written.add(at, field);
        }
        written
    }

    /// One more field: that of something that has come into a list.
    pub fn add(&mut self, at: F, field: AnyInputState) {
        self.texts.push(Text {
            at,
            field,
            kept: SharedString::default(),
            sent: None,
        });
    }

    /// What the field was for is gone.
    pub fn forget(&mut self, at: F) {
        self.texts.retain(|text| text.at != at);
        self.forgive(at);
    }

    fn text(&self, at: F) -> Option<&Text<F>> {
        self.texts.iter().find(|text| text.at == at)
    }

    pub fn value(&self, at: F, cx: &App) -> SharedString {
        self.text(at)
            .map_or_else(SharedString::default, |text| text.value(cx))
    }

    /// What the core has.
    pub fn kept(&self, at: F) -> SharedString {
        self.text(at)
            .map_or_else(SharedString::default, |text| text.kept.clone())
    }

    /// The fields that say something else than the core is going to have.
    fn new_ones(&self, cx: &App) -> Vec<F> {
        let is_new = |text: &&Text<F>| {
            let known = text.sent.as_ref().unwrap_or(&text.kept);
            text.value(cx) != *known
        };
        let new = self.texts.iter().filter(is_new);
        new.map(|text| text.at).collect()
    }

    /// What is written goes to the core now.
    fn send(&mut self, at: F, cx: &App) -> SharedString {
        let Some(text) = self.texts.iter_mut().find(|text| text.at == at) else {
            return SharedString::default();
        };
        let value = text.value(cx);
        text.sent = Some(value.clone());
        value
    }

    /// The core has answered to this text. Another may be on its way by now.
    fn arrived(&mut self, at: F, sent: &SharedString) {
        if let Some(text) = self.texts.iter_mut().find(|text| text.at == at) {
            text.sent.take_if(|on_its_way| on_its_way == sent);
        }
    }

    /// Shows what the core has now, unless the person has written something else.
    pub fn follow(
        &mut self,
        at: F,
        kept: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let kept = kept.into();
        let Some(text) = self.texts.iter_mut().find(|text| text.at == at) else {
            return;
        };
        let value = text.value(cx);
        // While something is on its way, the old text is what the person has gone back to.
        if text.sent.is_none() && value == text.kept && value != kept {
            text.set(kept.clone(), window, cx);
        }
        text.kept = kept;
    }

    /// The core has taken what was written: the field shows it the way the core keeps it.
    fn settle(&mut self, at: F, written: &str, window: &mut Window, cx: &mut App) {
        self.forgive(at);
        if let Some(text) = self.text(at) {
            let value = text.value(cx);
            // More may have been written since.
            if *value == *written && value != text.kept {
                text.set(text.kept.clone(), window, cx);
            }
        }
    }

    /// The person has changed their mind: the field shows what the core has.
    pub fn give_up(&self, at: F, window: &mut Window, cx: &mut App) {
        if let Some(text) = self.text(at) {
            text.set(text.kept.clone(), window, cx);
        }
    }

    pub fn refuse(&mut self, at: F, problem: SharedString) {
        self.forgive(at);
        self.problems.push((at, problem));
    }

    /// What is being corrected needs no blame. Answers whether there was any.
    pub fn forgive(&mut self, at: F) -> bool {
        let before = self.problems.len();
        self.problems.retain(|(blamed, _)| *blamed != at);
        self.problems.len() < before
    }

    pub fn problem(&self, at: F) -> Option<SharedString> {
        let mut problems = self.problems.iter();
        let problem = problems.find(|(blamed, _)| *blamed == at);
        problem.map(|(_, text)| text.clone())
    }

    /// Whichever field it is about.
    pub fn any_problem(&self) -> Option<SharedString> {
        self.problems.first().map(|(_, text)| text.clone())
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use gpui_kit::component::input::InputState;
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::*;
    use crate::ui::testing::Page;

    /// The core has not answered to the new text when the person writes the old one again.
    #[gpui_kit::test]
    fn a_text_that_was_changed_back_is_saved_too(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        page.window.update(|window, cx| {
            let field = cx.new(|cx| InputState::new(window, cx));
            let mut written = Written::new([((), field.clone().into())]);
            written.follow((), "old", window, cx);
            field.update(cx, |field, cx| field.set_value("new", window, cx));
            assert_eq!(written.new_ones(cx), [()]);
            let sent = written.send((), cx);
            assert_eq!(written.new_ones(cx), []);
            field.update(cx, |field, cx| field.set_value("old", window, cx));
            assert_eq!(written.new_ones(cx), [()]);
            written.follow((), "new", window, cx);
            written.arrived((), &sent);
            assert_eq!(written.value((), cx), "old");
            assert_eq!(written.new_ones(cx), [()]);
        });
    }
}
