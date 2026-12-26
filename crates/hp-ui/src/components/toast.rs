//! Short messages in the bottom right corner (07 §2.3). gpui-kit stacks them, times them and
//! pauses the timer under the pointer.
//!
//! The kit's toast has no live property, so Windows raises no event for it and a screen reader
//! stays silent. The announcer below speaks instead: two regions that live as long as the
//! window and take the text of each new toast. A region inside the toast would not do: the kit
//! moves older toasts when one arrives, and they would be read again.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::notification::Notification;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Global, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window,
    div, px,
};

use super::Callback;
use crate::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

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
    // The ground is painted now and the words with every frame: a toast keeps both colours, also
    // when the theme changes meanwhile.
    let accent = tokens(cx).accent;
    let (fill, on) = (accent.fill, accent.on);
    let toast = Notification::new()
        .p(px(18.))
        .rounded(metrics::RADIUS_ISLAND)
        .bg(fill)
        .text_color(on)
        .content(move |_, _, _| {
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .when(kind == ToastKind::Error, |this| {
                    this.child(Glyph::new(Icon::Alert, metrics::ICON))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_role(TextRole::BodyStrong)
                        .text_color(on)
                        .child(text.clone()),
                )
                .into_any_element()
        })
        .when_some(action, |toast, (label, run)| {
            toast.action(move |_, _, cx| {
                let run = run.clone();
                let look = ButtonCustomVariant::new(cx)
                    .color(on.opacity(0.14))
                    .foreground(on)
                    .hover(on.opacity(0.24))
                    .active(on.opacity(0.3));
                Button::new("toast-action")
                    .custom(look)
                    .h(metrics::CONTROL_SMALL)
                    .px(px(16.))
                    .label(label.clone())
                    .on_click(cx.listener(move |toast, _, window, cx| {
                        toast.dismiss(window, cx);
                        run(window, cx);
                    }))
            })
        })
        // Last: with a button the kit would keep it for good.
        .autohide(kind == ToastKind::Info);
    window.push_notification(toast, cx);
    window.refresh();
}
