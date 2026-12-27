//! The windows of the system in which a file, or a place for one, is chosen. One at a time: a
//! second press of the button must not open another over the first.

use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use gpui_kit::{App, Global, PathPromptOptions, Task};

/// Held for as long as such a window is open.
#[derive(Default)]
struct Open(Weak<()>);

impl Global for Open {}

/// What is chosen in the window of the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    Files,
    Folders,
}

/// The one the person chooses. Nothing when they have closed the window, or have one open already.
pub fn choose(wanted: Wanted, cx: &mut App) -> Task<Option<PathBuf>> {
    let chosen = prompt(wanted, false, cx);
    cx.spawn(async move |_| chosen.await?.into_iter().next())
}

/// The same with as many of them as the person likes.
pub fn choose_many(wanted: Wanted, cx: &mut App) -> Task<Option<Vec<PathBuf>>> {
    prompt(wanted, true, cx)
}

fn prompt(wanted: Wanted, multiple: bool, cx: &mut App) -> Task<Option<Vec<PathBuf>>> {
    let options = PathPromptOptions {
        files: wanted == Wanted::Files,
        directories: wanted == Wanted::Folders,
        multiple,
        prompt: None,
    };
    one(cx, |cx| cx.prompt_for_paths(options))
}

/// The place the person chooses for a new file with this name.
pub fn choose_place(name: &str, cx: &mut App) -> Task<Option<PathBuf>> {
    one(cx, |cx| cx.prompt_for_new_path(&usual_folder(), Some(name)))
}

fn one<T: 'static, Gone, Chosen>(cx: &mut App, open: impl FnOnce(&App) -> Chosen) -> Task<Option<T>>
where
    Chosen: Future<Output = Result<gpui_kit::Result<Option<T>>, Gone>> + 'static,
{
    let place = cx.default_global::<Open>();
    if place.0.upgrade().is_some() {
        return Task::ready(None);
    }
    let held = Rc::new(());
    place.0 = Rc::downgrade(&held);
    let chosen = open(cx);
    cx.spawn(async move |_| {
        let chosen = chosen.await;
        drop(held);
        // No answer: the system could not show the window.
        chosen.ok()?.ok()?
    })
}

/// Where files of the person usually go.
fn usual_folder() -> PathBuf {
    let folders = directories::UserDirs::new();
    let folder = folders.and_then(|folders| {
        let documents = folders.document_dir().map(Path::to_path_buf);
        documents.or_else(|| Some(folders.home_dir().to_path_buf()))
    });
    folder.unwrap_or_default()
}
