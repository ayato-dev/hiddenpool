//! Fields for passwords that stand one under another. One eye shows what is written in all of
//! them, and `Enter` leads from one to the next.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, Focusable as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};
use hp_domain::route::Password;
use hp_ui::components::form::{FormRow, TextField};
use hp_ui::components::icon_cell::IconCell;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::i18n;

pub enum PasswordEvent {
    Changed,
    /// `Enter` in the last field.
    Done,
}

pub struct PasswordFields {
    /// Each with the key of its name.
    fields: Vec<(&'static str, Entity<InputState>)>,
    is_shown: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PasswordEvent> for PasswordFields {}

impl PasswordFields {
    pub fn new(names: &[&'static str], window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fields: Vec<_> = names
            .iter()
            .map(|name| {
                let field = cx.new(|cx| InputState::new(window, cx).masked(true));
                (*name, field)
            })
            .collect();
        let subscriptions = fields.iter().enumerate().map(|(ix, (_, field))| {
            cx.subscribe_in(
                field,
                window,
                move |this, _, event, window, cx| match event {
                    InputEvent::Change => cx.emit(PasswordEvent::Changed),
                    InputEvent::PressEnter { .. } => match this.fields.get(ix + 1) {
                        Some(_) => this.focus(ix + 1, window, cx),
                        None => cx.emit(PasswordEvent::Done),
                    },
                    _ => {}
                },
            )
        });
        Self {
            _subscriptions: subscriptions.collect(),
            fields,
            is_shown: false,
        }
    }

    /// An empty one for a field that is not there.
    pub fn read(&self, ix: usize, cx: &gpui_kit::App) -> Password {
        let field = self.fields.get(ix).map(|(_, field)| field);
        field.map_or_else(Password::default, |field| {
            Password::new(field.read(cx).value().to_string())
        })
    }

    pub fn is_any_empty(&self, cx: &gpui_kit::App) -> bool {
        (0..self.fields.len()).any(|ix| self.read(ix, cx).is_empty())
    }

    pub fn focus(&self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, field)) = self.fields.get(ix) {
            field.update(cx, |field, cx| field.focus(window, cx));
        }
    }

    pub fn clear(&self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, field)) = self.fields.get(ix) {
            field.update(cx, |field, cx| field.set_value("", window, cx));
        }
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_shown = !self.is_shown;
        let is_masked = !self.is_shown;
        for (_, field) in &self.fields {
            field.update(cx, |field, cx| field.set_masked(is_masked, window, cx));
        }
        cx.notify();
    }

    fn eye(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (icon, label) = if self.is_shown {
            (Icon::EyeClosed, "password.hide")
        } else {
            (Icon::Eye, "password.show")
        };
        let this = cx.entity();
        IconCell::new(
            "password-eye",
            icon,
            i18n::text(label, cx),
            move |window, cx| {
                this.update(cx, |this, cx| this.show(window, cx));
            },
        )
        .large()
    }
}

impl Render for PasswordFields {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let mut is_typing = false;
        let mut rows = Vec::new();
        for (ix, (name, field)) in self.fields.iter().enumerate() {
            is_typing |= field.focus_handle(cx).is_focused(window);
            let name = i18n::text(name, cx);
            rows.push(
                FormRow::new(name.clone())
                    .child(TextField::new(field, name))
                    .children((ix == 0).then(|| self.eye(cx))),
            );
        }
        let caps = is_typing && window.capslock().on;
        let hint = caps.then(|| {
            div()
                .px(metrics::CELL)
                .py(px(14.))
                .text_role(TextRole::Body)
                .text_color(t.text.secondary)
                .child(i18n::text("password.caps_lock", cx))
        });
        div()
            .border_t_1()
            .border_color(t.line.cell)
            .children(rows)
            .children(hint)
    }
}
