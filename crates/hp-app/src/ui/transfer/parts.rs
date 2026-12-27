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
        FilePart::Proxies => "transfer.parts.proxies",
        FilePart::Extensions => "transfer.parts.extensions",
        FilePart::Labels => "transfer.parts.labels",
    }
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
    let is_on = !without.contains(&part);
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
