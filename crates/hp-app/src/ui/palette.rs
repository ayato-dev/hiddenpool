//! The command palette (07 §9): type what you want, in any keyboard layout.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem};
use gpui_kit::{Action, App, IntoElement, ParentElement as _, Window};
use hp_ui::components::dialog;
use hp_ui::components::tile::Tile;
use hp_ui::{Icon, Tone, metrics};

use super::actions::{CopyReport, SHORTCUTS, ShowShortcuts, StopAgents, SwitchTheme, open};
use super::choose::{self, SearchList};
use super::i18n;
use super::section::Section;

/// Something the palette can do.
struct Entry {
    title: &'static str,
    sign: (Icon, Tone),
    action: Box<dyn Action>,
}

/// The groups of the palette: the key of the heading and what is under it.
fn groups() -> [(&'static str, Vec<Entry>); 2] {
    let go_to = Section::ALL.map(|section| Entry {
        title: section.name_key(),
        sign: section.sign(),
        action: open(section),
    });
    let act = |title, icon, action| Entry {
        title,
        sign: (icon, Tone::Sand),
        action,
    };
    let actions = vec![
        act(
            "palette.switch_theme",
            Icon::Moon,
            Box::new(SwitchTheme) as Box<dyn Action>,
        ),
        act("agents.stop_all", Icon::Stop, Box::new(StopAgents)),
        act("palette.copy_report", Icon::Copy, Box::new(CopyReport)),
        act("shortcuts.title", Icon::Keyboard, Box::new(ShowShortcuts)),
    ];
    [
        ("palette.go_to", go_to.into()),
        ("palette.actions", actions),
    ]
}

pub fn show(window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let list = Rc::new(SearchList::new(window, cx));
    let search = Rc::clone(&list);
    window.open_dialog(cx, move |dialog, window, cx| {
        let list = list.show(i18n::locale(cx), window, cx, fill);
        dialog::framed(dialog, metrics::WINDOW, cx).child(list)
    });
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    search.focus(window, cx);
}

fn fill(list: Command, cx: &App) -> Command {
    let nothing = i18n::text("palette.nothing", cx);
    let list = list
        .aria_label(i18n::text("palette.name", cx))
        .placeholder(i18n::text("palette.placeholder", cx))
        .empty(move |_, _, _| nothing.clone())
        .on_confirm(|chosen, window, cx| {
            window.close_dialog(cx);
            let [go_to, actions] = groups();
            let group = if chosen.section == 0 {
                go_to.1
            } else {
                actions.1
            };
            if let Some(entry) = group.into_iter().nth(chosen.row) {
                window.dispatch_action(entry.action, cx);
            }
        });
    groups().into_iter().fold(list, |list, (heading, entries)| {
        list.group(
            CommandGroup::new()
                .label(i18n::text(heading, cx))
                .items(entries.iter().map(|entry| item(entry, cx))),
        )
    })
}

fn item(entry: &Entry, cx: &App) -> CommandItem {
    let title = i18n::text(entry.title, cx);
    // The kit would show the keys of the current layout, `Ctrl+Б` for `Ctrl+,`. Everywhere in
    // the program keys are named by their Latin letters.
    let keys = SHORTCUTS
        .iter()
        .find(|shortcut| shortcut.runs(&*entry.action))
        .map(super::actions::Shortcut::label);
    let (shown, (icon, tone)) = (title.clone(), entry.sign);
    CommandItem::new()
        .keywords([other_layout(&title)])
        .label(title)
        .child(move |_, _| {
            let tile = Tile::new(icon, tone).size(metrics::TILE_SMALL);
            let keys = keys.clone().map(IntoElement::into_any_element);
            choose::row(Some(tile.into_any_element()), shown.clone(), keys)
        })
}

const LATIN: &str = "`qwertyuiop[]asdfghjkl;'zxcvbnm,.";
const CYRILLIC: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю";

/// What comes out when `text` is typed with the other keyboard layout on.
fn other_layout(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|letter| {
            LATIN
                .chars()
                .zip(CYRILLIC.chars())
                .find_map(|(latin, cyrillic)| match letter {
                    letter if letter == latin => Some(cyrillic),
                    letter if letter == cyrillic => Some(latin),
                    _ => None,
                })
                .unwrap_or(letter)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_in_the_wrong_layout_still_matches() {
        assert_eq!(other_layout("Прокси"), "ghjrcb");
        assert_eq!(other_layout("shop"), "ырщз");
        assert_eq!(other_layout("1 2"), "1 2");
    }
}
