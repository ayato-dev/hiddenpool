//! The fields of a window whose texts the core keeps: each is saved when the person leaves it.

use gpui_kit::component::input::AnyInputState;
use gpui_kit::{App, SharedString, Window};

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
        let text = |(at, field)| Text {
            at,
            field,
            kept: SharedString::default(),
        };
        Self {
            texts: fields.into_iter().map(text).collect(),
            problem: None,
        }
    }

    fn text(&self, at: F) -> Option<&Text<F>> {
        self.texts.iter().find(|text| text.at == at)
    }

    pub fn value(&self, at: F, cx: &App) -> SharedString {
        self.text(at)
            .map_or_else(SharedString::default, |text| text.value(cx))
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
}
