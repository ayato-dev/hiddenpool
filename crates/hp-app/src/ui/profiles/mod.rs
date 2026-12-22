//! The section "Profiles" (07 §3).

mod checkup;
mod create;
mod details;
pub mod entries;
mod fingerprint;
pub mod gate;
mod labels;
pub mod opening;
pub mod password;
#[cfg(all(test, feature = "test-support"))]
mod password_tests;
mod rows;
mod screen;
mod store;
#[cfg(all(test, feature = "test-support"))]
mod tests;
mod view;

use gpui_kit::{App, Hsla, SharedString};
use hp_domain::profile::{EngineId, LabelColor, ProfileCard};
use hp_domain::text::TextProblem;
use hp_ui::theme::Labels;
use hp_ui::tokens;

use super::core_link::send;
use super::section::Section;
use super::{Ui, i18n};

pub use details::chosen;
pub use screen::ProfilesScreen;
#[cfg(feature = "test-support")]
pub use screen::ask_to_purge;
#[cfg(all(test, feature = "test-support"))]
pub use store::Lists;
pub use store::ProfilesStore;

#[cfg(feature = "test-support")]
pub fn edit_groups(window: &mut gpui_kit::Window, cx: &mut App) {
    labels::open(labels::List::Groups, window, cx);
}

/// Why a text cannot be saved, for the line under its field. `empty` is the key of what to say
/// about an empty one.
pub fn explain_text(problem: TextProblem, empty: &str, cx: &App) -> SharedString {
    match problem {
        TextProblem::Empty => i18n::text(empty, cx),
        TextProblem::TooLong(max) => i18n::text_counted("form.too_long", max, cx),
        TextProblem::Forbidden(_) => i18n::text("form.forbidden", cx),
    }
}

fn label_color(color: LabelColor, cx: &App) -> Hsla {
    let Labels {
        gray,
        green,
        blue,
        plum,
        red,
        orange,
        yellow,
        brown,
    } = tokens(cx).label;
    match color {
        LabelColor::Gray => gray,
        LabelColor::Green => green,
        LabelColor::Blue => blue,
        LabelColor::Plum => plum,
        LabelColor::Red => red,
        LabelColor::Orange => orange,
        LabelColor::Yellow => yellow,
        LabelColor::Brown => brown,
    }
}

/// The names of engines are the same in every language.
pub fn engine_name(engine: &EngineId) -> SharedString {
    if *engine == EngineId::ALIASMODE {
        "AliasMode".into()
    } else if *engine == EngineId::CAMOUCAT {
        "Camoucat".into()
    } else {
        engine.to_string().into()
    }
}

/// `AliasMode 159`: the part of the version people know.
fn browser(card: &ProfileCard, cx: &App) -> SharedString {
    if card.is_locked() {
        return i18n::text("password.locked", cx);
    }
    let major = card.engine_version.split('.').next().unwrap_or_default();
    format!("{} {major}", engine_name(&card.engine)).into()
}

/// Opens the page of the profiles with those whose `field` of the search has exactly this name.
pub fn show_with(field: &str, name: &str, cx: &mut App) {
    let query = format!("{field}:\"={}\"", name.replace('"', ""));
    let ui = Ui::global(cx);
    let (section, wanted) = (ui.section.clone(), ui.wanted_profiles.clone());
    section.update(cx, |section, cx| {
        *section = Section::Profiles;
        cx.notify();
    });
    wanted.update(cx, |wanted, cx| {
        *wanted = Some(query);
        cx.notify();
    });
}
