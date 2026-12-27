//! Profiles in a file (07 §3.12): saved for another computer and taken in from one. The work
//! goes on under a bar over every page, and the person may do something else meanwhile.

mod export;
mod import;
mod parts;
#[cfg(all(test, feature = "test-support"))]
mod tests;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::{App, AppContext as _, Entity, ParentElement as _, Window};
use hp_domain::command::{Command, Request};
use hp_ui::Icon;
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::banner::Banner;
use hp_ui::components::toast::{self, ToastKind};
use tokio_util::sync::CancellationToken;

use super::sounds::{self, Sound};
use super::{Ui, i18n, window};

pub use export::ask as ask_to_export;
#[cfg(feature = "test-support")]
pub use import::pretend as pretend_import;
pub use import::{choose_file, is_ours, open as open_file};

/// What is done with a file now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Export,
    Import,
}

struct Now {
    kind: Kind,
    count: usize,
    /// `None`: nobody can tell yet.
    share: Option<f32>,
    stop: CancellationToken,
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
            kind: Kind::Export,
            count: 12,
            share: Some(0.45),
            stop: CancellationToken::new(),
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
    let key = match now.kind {
        Kind::Export => "transfer.exporting",
        Kind::Import => "transfer.importing",
    };
    let mut text = i18n::text_counted(key, now.count, cx).to_string();
    if let Some(share) = now.share {
        // A share is between nothing and everything.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "see above"
        )]
        let share = i18n::number((share * 100.) as usize, cx);
        let share = i18n::text_with("transfer.share", "share", &share, cx);
        text = format!("{text}, {share}");
    }
    let stop = now.stop.clone();
    let stop = Action::new(
        "transfer-stop",
        i18n::text("transfer.stop", cx),
        ActionLook::Quiet,
        move |_, _| stop.cancel(),
    );
    Some(
        Banner::new("transfer", text)
            .calm(Icon::Hourglass)
            .child(stop.small()),
    )
}

/// Tells the person when a file is at work already. Ask before anything they have prepared for
/// the next one is gone.
fn is_busy(window: &mut Window, cx: &mut App) -> bool {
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
    count: usize,
    request: R,
    cx: &mut App,
    then: impl FnOnce(R::Output, &mut Window, &mut App) + 'static,
) where
    R: Request + Into<Command>,
{
    let transfer = store(cx);
    let (mut watching, answer) = Ui::global(cx).core.operate(request);
    transfer.update(cx, |transfer, cx| {
        transfer.now = Some(Now {
            kind,
            count,
            share: None,
            stop: watching.stop.clone(),
        });
        cx.notify();
    });
    let shown = transfer.clone();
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
                Err(error) => {
                    let text = window::explain(&error, cx);
                    window::tell_error(&text, cx);
                }
            }
        });
    })
    .detach();
}

/// The button of a toast that shows a file in its folder.
pub fn show_file(path: &Path, cx: &App) -> (gpui_kit::SharedString, Callback) {
    let path: PathBuf = path.to_path_buf();
    let run: Callback = Rc::new(move |_, cx| cx.reveal_path(&path));
    (i18n::text("transfer.show_file", cx), run)
}

/// Where files of the person usually go.
pub fn usual_folder() -> PathBuf {
    let folders = directories::UserDirs::new();
    let folder = folders.and_then(|folders| {
        let documents = folders.document_dir().map(Path::to_path_buf);
        documents.or_else(|| Some(folders.home_dir().to_path_buf()))
    });
    folder.unwrap_or_default()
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
