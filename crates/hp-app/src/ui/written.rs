//! The fields of a window whose texts the core keeps: each is saved when the person leaves it.

use gpui_kit::component::input::AnyInputState;
use gpui_kit::{App, Context, EventEmitter, SharedString, Subscription, Window};
use tokio_util::task::task_tracker::TaskTrackerToken;

use super::Ui;
use super::core_link::CoreLink;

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

/// Calls `save` when the fields go away with their window and when the program ends: nobody tells
/// the one the person is typing in that it has been left.
pub fn save_at_the_end<T: 'static>(
    save: fn(&mut T, &mut App),
    cx: &mut Context<T>,
) -> [Subscription; 2] {
    let ending = Ui::global(cx).ending.clone();
    [
        cx.on_release(save),
        cx.subscribe(&ending, move |this, _, _: &End, cx| save(this, cx)),
    ]
}

struct Text<F> {
    at: F,
    field: AnyInputState,
    /// What the core has.
    kept: SharedString,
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
    problem: Option<(F, SharedString)>,
}

impl<F: Copy + Eq> Written<F> {
    pub fn new(fields: impl IntoIterator<Item = (F, AnyInputState)>) -> Self {
        let mut written = Self {
            texts: Vec::new(),
            problem: None,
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

    /// The fields that say something else than the core.
    pub fn new_ones(&self, cx: &App) -> Vec<F> {
        let texts = self.texts.iter();
        let new = texts.filter(|text| text.value(cx) != text.kept);
        new.map(|text| text.at).collect()
    }

    pub fn is_new(&self, at: F, cx: &App) -> bool {
        self.new_ones(cx).contains(&at)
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
        if value == text.kept && value != kept {
            text.set(kept.clone(), window, cx);
        }
        text.kept = kept;
    }

    /// The core has taken what was written: the field shows it the way the core keeps it.
    pub fn settle(&mut self, at: F, written: &str, window: &mut Window, cx: &mut App) {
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
        self.problem = Some((at, problem));
    }

    /// What is being corrected needs no blame. Answers whether there was any.
    pub fn forgive(&mut self, at: F) -> bool {
        self.problem.take_if(|(blamed, _)| *blamed == at).is_some()
    }

    pub fn problem(&self, at: F) -> Option<SharedString> {
        let problem = self.problem.as_ref().filter(|(blamed, _)| *blamed == at);
        problem.map(|(_, text)| text.clone())
    }

    /// Whichever field it is about.
    pub fn any_problem(&self) -> Option<SharedString> {
        self.problem.as_ref().map(|(_, text)| text.clone())
    }
}
