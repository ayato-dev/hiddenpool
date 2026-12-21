//! Short messages in the bottom right corner (07 §2.3). gpui-kit stacks them, times them and
//! pauses the timer under the pointer.
//!
//! The kit's toast has no live property, so Windows raises no event for it and a screen reader
//! stays silent. The announcer below speaks instead: two regions that live as long as the
//! window and take the text of each new toast. A region inside the toast would not do: the kit
//! moves older toasts when one arrives, and they would be read again.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::notification::Notification;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Global, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window,
    div, px,
};

use super::Callback;
use crate::{Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    /// Leaves on its own.
    Info,
    /// Stays until the person closes it.
    Error,
}

/// What one region says now. Windows announces a change of the text only, so the same message
/// twice in a row gets an invisible mark the second time.
#[derive(Default)]
struct Speech {
    text: SharedString,
    marked: bool,
}

impl Speech {
    fn say(&mut self, text: &SharedString) {
        self.marked = !self.marked;
        self.text = if self.marked {
            format!("{text}\u{200b}").into()
        } else {
            text.clone()
        };
    }
}

#[derive(Default)]
struct Speeches {
    polite: Speech,
    urgent: Speech,
}

impl Global for Speeches {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Speeches::default());
}

/// The voice of the toasts, invisible. Render it once at the root of the window.
#[derive(Debug, IntoElement)]
pub struct ToastAnnouncer;

impl RenderOnce for ToastAnnouncer {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let speeches = cx.global::<Speeches>();
        div()
            .absolute()
            .size_0()
            .overflow_hidden()
            .child(LiveRegion::new(
                "announce-polite",
                speeches.polite.text.clone(),
            ))
            .child(LiveRegion::new("announce-urgent", speeches.urgent.text.clone()).assertive())
    }
}

/// Shows a toast, with a button if there is something to do about it.
pub fn show(
    kind: ToastKind,
    text: impl Into<SharedString>,
    action: Option<(SharedString, Callback)>,
    window: &mut Window,
    cx: &mut App,
) {
    let text = text.into();
    let speeches = cx.global_mut::<Speeches>();
    match kind {
        ToastKind::Info => speeches.polite.say(&text),
        ToastKind::Error => speeches.urgent.say(&text),
    }
    let toast = Notification::new()
        .autohide(kind == ToastKind::Info)
        .p(px(16.))
        .border_color(tokens(cx).text.primary)
        .content(move |_, _, cx| {
            let t = tokens(cx);
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .when(kind == ToastKind::Error, |this| {
                    this.child(
                        div()
                            .text_color(t.signal.fg)
                            .child(PixelIcon::new(Icon::Alert, metrics::ICON)),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_role(TextRole::Body)
                        .text_color(t.text.primary)
                        .child(text.clone()),
                )
                .into_any_element()
        })
        .when_some(action, |toast, (label, run)| {
            toast.action(move |_, _, _| {
                let run = run.clone();
                Button::new("toast-action")
                    .ghost()
                    .label(label.clone())
                    .on_click(move |_, window, cx| run(window, cx))
            })
        });
    window.push_notification(toast, cx);
    window.refresh();
}
