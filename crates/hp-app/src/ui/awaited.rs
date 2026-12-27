//! Windows that ask the core for something and stay until it has answered. Their button shows that
//! it is being done. What is wrong is told in the window, or by a toast when the person has closed
//! it meanwhile.

use gpui_kit::component::WindowExt;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::{
    App, AsyncApp, Context, Entity, ParentElement as _, Render, SharedString, WeakEntity, Window,
};
use hp_domain::error::CommandError;
use hp_ui::components::dialog;
use hp_ui::metrics;

use super::window;

/// What such a window knows of its answer.
#[derive(Default)]
pub struct Awaited {
    /// The window itself: another may be open over it when the answer comes.
    dialog: Option<DialogId>,
    is_busy: bool,
    problem: Option<SharedString>,
}

/// What stands in such a window.
pub trait Awaits: Render {
    fn awaited(&mut self) -> &mut Awaited;
}

impl Awaited {
    pub fn is_busy(&self) -> bool {
        self.is_busy
    }

    /// Whether to ask now: a second press must not ask twice.
    pub fn begin(&mut self) -> bool {
        self.problem = None;
        !std::mem::replace(&mut self.is_busy, true)
    }

    /// Nothing is being done any more, and the window stays.
    pub fn end(&mut self) {
        self.is_busy = false;
    }

    pub fn problem(&self) -> Option<SharedString> {
        self.problem.clone()
    }

    pub fn blame(&mut self, problem: SharedString) {
        self.problem = Some(problem);
    }

    /// Closes the window, if the person has not done that already.
    pub fn close(&self, window: &mut Window, cx: &mut App) {
        if let Some(dialog) = self.dialog {
            window.close_dialog_by_id(dialog, cx);
        }
    }

    /// What is being corrected needs no blame. Answers whether there was any.
    pub fn forgive(&mut self) -> bool {
        self.problem.take().is_some()
    }
}

/// Opens the window. Its `title` may change with what stands in it.
pub fn open<T: Awaits>(
    contents: &Entity<T>,
    title: impl Fn(&T, &App) -> SharedString + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let shown = contents.clone();
    let dialog = window.open_dialog(cx, move |dialog, _, cx| {
        let title = title(shown.read(cx), cx);
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(shown.clone())
    });
    contents.update(cx, |contents, _| contents.awaited().dialog = Some(dialog));
}

/// Waits for the answer to what `this` has asked. `None`: it was a refusal, and the person knows
/// why. After any other answer the window is busy until it is closed or told to end.
pub async fn hear<T: Awaits, O>(
    this: &WeakEntity<T>,
    answer: impl Future<Output = Result<O, CommandError>>,
    cx: &AsyncApp,
) -> Option<O> {
    match answer.await {
        Ok(output) => Some(output),
        Err(error) => {
            cx.update(|cx| refuse(this, window::explain(&error, cx), cx));
            None
        }
    }
}

/// Nothing has come of what `this` has asked for.
pub fn refuse<T: Awaits>(this: &WeakEntity<T>, problem: SharedString, cx: &mut App) {
    // One that is on its way out is still there, but nobody reads it any more.
    let is_open = window::with_window(cx, WindowExt::has_active_dialog);
    match this.upgrade().filter(|_| is_open == Some(true)) {
        Some(this) => this.update(cx, |this, cx: &mut Context<T>| {
            this.awaited().end();
            this.awaited().blame(problem);
            cx.notify();
        }),
        None => window::tell_error(&problem, cx),
    }
}
