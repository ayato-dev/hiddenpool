//! Profiles in a file (07 §3.12): saved for another computer and taken in from one. The work
//! goes on under a bar over every page, and the person may do something else meanwhile.

mod export;
mod import;
mod parts;
#[cfg(all(test, feature = "test-support"))]
mod tests;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::{App, AppContext as _, Entity, ParentElement as _, SharedString, Window};
use hp_domain::command::cookies::{CookieExport, CookieExportOutput};
use hp_domain::command::{Command, Request};
use hp_domain::error::CommandError;
use hp_ui::Icon;
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::banner::Banner;
use hp_ui::components::toast::{self, ToastKind};
use tokio_util::sync::CancellationToken;

use super::sounds::{self, Sound};
use super::{Ui, exchange, i18n, window};

pub use export::ask as ask_to_export;
#[cfg(feature = "test-support")]
pub use import::pretend as pretend_import;
pub use import::{choose_file, is_ours, open as open_file};

/// What is done with a file now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// So many profiles are saved.
    Export(usize),
    /// So many are taken in.
    Import(usize),
    /// The cookies of a profile are saved.
    Cookies,
}

struct Now {
    kind: Kind,
    /// `None`: nobody can tell.
    share: Option<f32>,
    /// `None`: it is over in a moment.
    stop: Option<CancellationToken>,
}

/// One file at a time: the disk is the narrow place.
#[derive(Default)]
pub struct TransferStore {
    now: Option<Now>,
}

impl TransferStore {
    /// What a picture needs.
    #[cfg(feature = "test-support")]
    pub fn pretend(&mut self, is_at_work: bool, cx: &mut gpui_kit::Context<Self>) {
        self.now = is_at_work.then(|| Now {
            kind: Kind::Export(12),
            share: Some(0.45),
            stop: Some(CancellationToken::new()),
        });
        cx.notify();
    }
}

fn store(cx: &App) -> Entity<TransferStore> {
    Ui::global(cx).transfer.clone()
}

/// How far the work with a file is.
pub fn bar(cx: &App) -> Option<Banner> {
    let now = store(cx);
    let now = now.read(cx).now.as_ref()?;
    let mut text = match now.kind {
        Kind::Export(count) => i18n::text_counted("transfer.exporting", count, cx),
        Kind::Import(count) => i18n::text_counted("transfer.importing", count, cx),
        Kind::Cookies => i18n::text("cookies.saving", cx),
    };
    if let Some(share) = now.share {
        // A share is between nothing and everything.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "see above"
        )]
        let share = i18n::number((share * 100.) as usize, cx);
        let share = i18n::text_with("transfer.share", "share", &share, cx);
        text = format!("{text}, {share}").into();
    }
    let stop = now.stop.clone().map(|stop| {
        let is_stopping = stop.is_cancelled();
        let press = move |window: &mut Window, _: &mut App| {
            stop.cancel();
            window.refresh();
        };
        let label = i18n::text("transfer.stop", cx);
        let stop = Action::new("transfer-stop", label, ActionLook::Quiet, press);
        stop.small().busy(is_stopping)
    });
    let bar = Banner::new("transfer", text).calm(Icon::Hourglass);
    Some(bar.children(stop))
}

/// What is done with a file now, as the texts of the end of the program call it.
pub fn at_work(cx: &App) -> Option<&'static str> {
    let now = store(cx).read(cx).now.as_ref()?;
    Some(match now.kind {
        Kind::Import(_) => "import",
        Kind::Export(_) | Kind::Cookies => "export",
    })
}

/// Tells the person when a file is at work already. Ask before anything they have prepared for
/// the next one is gone.
pub fn is_busy(window: &mut Window, cx: &mut App) -> bool {
    let is_busy = store(cx).read(cx).now.is_some();
    if is_busy {
        let text = i18n::text("transfer.busy", cx);
        toast::show(ToastKind::Info, text, None, window, cx);
    }
    is_busy
}

/// Runs a long command under the bar; `then` hears its answer when it has not been stopped. Only
/// one can run at a time, see [`is_busy`].
fn run<R>(
    kind: Kind,
    request: R,
    cx: &mut App,
    then: impl FnOnce(R::Output, &mut Window, &mut App) + 'static,
) where
    R: Request + Into<Command>,
{
    let (mut watching, answer) = Ui::global(cx).core.operate(request);
    let now = Now {
        kind,
        share: None,
        stop: Some(watching.stop.clone()),
    };
    show_until(answer, now, cx, then);
    let shown = store(cx);
    cx.spawn(async move |cx| {
        while watching.share.changed().await.is_ok() {
            let share = *watching.share.borrow_and_update();
            shown.update(cx, |transfer, cx| {
                if let Some(now) = &mut transfer.now {
                    now.share = share;
                    cx.notify();
                }
            });
        }
    })
    .detach();
}

/// Saves cookies into a file. The browser opens aside for that, which takes some seconds.
pub fn save_cookies(
    request: CookieExport,
    cx: &mut App,
    then: impl FnOnce(CookieExportOutput, &mut Window, &mut App) + 'static,
) {
    let answer = Ui::global(cx).core.call(request);
    let now = Now {
        kind: Kind::Cookies,
        share: None,
        stop: None,
    };
    show_until(async move { answer.await.map(Some) }, now, cx, then);
}

/// Tells in the bar what is done `now` until the answer comes. `None`: it has been stopped.
fn show_until<T: 'static>(
    answer: impl Future<Output = Result<Option<T>, CommandError>> + 'static,
    now: Now,
    cx: &mut App,
    then: impl FnOnce(T, &mut Window, &mut App) + 'static,
) {
    let transfer = store(cx);
    transfer.update(cx, |transfer, cx| {
        transfer.now = Some(now);
        cx.notify();
    });
    cx.spawn(async move |cx| {
        let answer = answer.await;
        cx.update(|cx| {
            transfer.update(cx, |transfer, cx| {
                transfer.now = None;
                cx.notify();
            });
            match answer {
                Ok(Some(output)) => {
                    sounds::play(Sound::Done, cx);
                    window::with_window(cx, |window, cx| then(output, window, cx));
                }
                // The person has stopped it and knows.
                Ok(None) => {}
                Err(error) => exchange::refuse(&error, cx),
            }
        });
    })
    .detach();
}

/// Tells how the work has ended, the good news first. `lost`: the extensions that have not come
/// along, and how that is told.
fn tell_end(
    mut texts: Vec<SharedString>,
    (key, lost): (&str, &[String]),
    show: Option<(SharedString, Callback)>,
    window: &mut Window,
    cx: &mut App,
) {
    if !lost.is_empty() {
        texts.push(i18n::text_with(key, "names", &lost.join(", "), cx));
    }
    // Whatever there is to do about it must not leave by itself.
    let kind = if texts.len() > 1 {
        ToastKind::Error
    } else {
        ToastKind::Info
    };
    toast::show(kind, texts.join(" "), show, window, cx);
}

/// The button of a toast that shows a file in its folder.
pub fn show_file(path: &Path, cx: &App) -> (SharedString, Callback) {
    let path: PathBuf = path.to_path_buf();
    let run: Callback = Rc::new(move |_, cx| cx.reveal_path(&path));
    (i18n::text("transfer.show_file", cx), run)
}

/// A name for a file: without what Windows does not take.
pub fn file_name(text: &str) -> String {
    let is_bad = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
    let name: String = text
        .chars()
        .map(|c| if is_bad(c) { ' ' } else { c })
        .take(80)
        .collect();
    let name = name.trim().trim_end_matches('.').to_owned();
    if name.is_empty() {
        "HiddenPool".to_owned()
    } else {
        name
    }
}

pub fn new_store(cx: &mut App) -> Entity<TransferStore> {
    cx.new(|_| TransferStore::default())
}
