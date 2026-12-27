//! What goes along with the profiles: the same switches where a file is made and where it is
//! read.

use std::collections::BTreeSet;

use gpui_kit::Context;
use hp_domain::command::transfer::FilePart;
use hp_ui::components::form::FormRow;
use hp_ui::components::switch::Switch;

use crate::ui::i18n;

fn name(part: FilePart) -> &'static str {
    match part {
        FilePart::BrowserData => "transfer.parts.browser_data",
        FilePart::Downloads => "transfer.parts.downloads",
        FilePart::Proxies => "transfer.parts.proxies",
        FilePart::Extensions => "transfer.parts.extensions",
        FilePart::Labels => "transfer.parts.labels",
    }
}

fn has(without: &BTreeSet<FilePart>, part: FilePart) -> bool {
    !without.contains(&part)
}

/// Whether anything comes of the switch now.
pub fn is_offered(part: FilePart, without: &BTreeSet<FilePart>) -> bool {
    part != FilePart::Downloads || has(without, FilePart::BrowserData)
}

/// Whether a profile with a password keeps something of what is left out: nobody but that password
/// gets to it.
pub fn stay_under_a_password(without: &BTreeSet<FilePart>) -> bool {
    let has = |part| has(without, part);
    let is_whole = has(FilePart::Downloads) && has(FilePart::Extensions);
    !has(FilePart::Labels) || has(FilePart::BrowserData) && !is_whole
}

/// A switch that is on unless the part stays behind. The window hears of a press in `change`.
pub fn row<T: 'static>(
    part: FilePart,
    without: &BTreeSet<FilePart>,
    change: fn(&mut T, FilePart, bool),
    cx: &Context<T>,
) -> FormRow {
    let (this, name) = (cx.entity(), i18n::text(name(part), cx));
    let id = ("file-part", part as usize);
    let is_on = has(without, part);
    let switch = Switch::new(id, name.clone(), is_on, move |is_on, _, cx| {
        this.update(cx, |this, cx| {
            change(this, part, is_on);
            cx.notify();
        });
    });
    FormRow::new(name, switch)
}

pub fn put(without: &mut BTreeSet<FilePart>, part: FilePart, is_on: bool) {
    if is_on {
        without.remove(&part);
    } else {
        without.insert(part);
    }
}
