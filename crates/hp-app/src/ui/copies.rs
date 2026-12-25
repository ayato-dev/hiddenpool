//! Copies of the database (07 §8.2): the person chooses one, and everything is as it was then.

use gpui_kit::{App, SharedString, Window};
use hp_domain::backup::Copy;
use hp_domain::command::upkeep::{BackupList, BackupRestore};
use hp_ui::Icon;
use hp_ui::components::toast::{self, ToastKind};

use super::choose::{self, Offer, Sign};
use super::confirm::{self, Question};
use super::core_link::send;
use super::{format, i18n, window};

/// `22 декабря, 20:14, 12 профилей`.
fn name(copy: &Copy, cx: &App) -> SharedString {
    let at = format::moment(copy.created_at, cx);
    match copy.profiles {
        Some(count) => {
            let count = usize::try_from(count).unwrap_or(usize::MAX);
            let count = i18n::text_counted("copies.profiles", count, cx);
            format!("{at}, {count}").into()
        }
        None => at,
    }
}

pub fn choose(_: &mut Window, cx: &mut App) {
    send(BackupList {}, cx, |copies, window, cx| {
        if copies.is_empty() {
            let text = i18n::text("copies.none", cx);
            toast::show(ToastKind::Info, text, None, window, cx);
        } else {
            show(&copies, window, cx);
        }
    });
}

fn show(copies: &[Copy], window: &mut Window, cx: &mut App) {
    let offers: Vec<Offer> = copies
        .iter()
        .map(|copy| Offer {
            value: copy.name.clone(),
            label: name(copy, cx),
            sign: Some(Sign::Icon(Icon::Undo)),
            note: None,
        })
        .collect();
    let shown = offers.clone();
    let ask = move |value: String, _: &mut Window, cx: &mut App| {
        let label = shown.iter().find(|offer| offer.value == value);
        let label = label.map_or_default(|offer| offer.label.clone());
        // The list is still closing.
        cx.defer(move |cx| {
            window::with_window(cx, |window, cx| confirm_it(value, &label, window, cx));
        });
    };
    let placeholder = i18n::text("copies.which", cx);
    choose::open(placeholder, offers, ask, window, cx);
}

/// A few copies for a picture.
#[cfg(feature = "test-support")]
pub fn pretend(window: &mut Window, cx: &mut App) {
    use hp_domain::backup::CopyKind;

    const DAY: i64 = 24 * 60 * 60 * 1000;
    let copy = |days: i64| Copy {
        name: format!("daily/{days}"),
        kind: CopyKind::Daily,
        created_at: 1_797_969_240_000 - days * DAY,
        profiles: Some(12),
        size: 1,
    };
    show(&[0, 1, 2, 3].map(copy), window, cx);
}

fn confirm_it(name: String, label: &str, window: &mut Window, cx: &mut App) {
    let question = Question {
        title: i18n::text("copies.title", cx),
        text: i18n::text_with("copies.text", "copy", label, cx),
        yes: i18n::text("copies.yes", cx),
    };
    let restore = move |_: &mut Window, cx: &mut App| {
        let name = name.clone();
        send(BackupRestore { name }, cx, |_, _, _| {});
    };
    confirm::ask(question, restore, window, cx);
}
