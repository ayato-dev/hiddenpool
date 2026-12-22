//! The section "Profiles" (07 §3).

mod create;
mod details;
mod entries;
mod fingerprint;
mod labels;
mod opening;
mod rows;
mod screen;
mod selection;
mod store;
#[cfg(all(test, feature = "test-support"))]
mod tests;

use gpui_kit::{App, Hsla, SharedString, Window};
use hp_domain::command::{Command, Request};
use hp_domain::profile::{EngineId, LabelColor, ProfileCard};
use hp_domain::text::TextProblem;
use hp_ui::theme::Labels;
use hp_ui::tokens;

use super::{Ui, i18n, window};

pub use screen::ProfilesScreen;
#[cfg(feature = "test-support")]
pub use screen::ask_to_purge;
pub use store::ProfilesStore;

#[cfg(feature = "test-support")]
pub fn edit_groups(window: &mut Window, cx: &mut App) {
    labels::open(labels::List::Groups, window, cx);
}

/// Sends a change to the core. A refusal is told with a toast; after success `then` gets the
/// answer, and the lists follow by themselves with the next event of the core.
fn send<R>(request: R, cx: &mut App, then: impl FnOnce(R::Output, &mut Window, &mut App) + 'static)
where
    R: Request + Into<Command>,
{
    let answer = Ui::global(cx).core.call(request);
    cx.spawn(async move |cx| {
        let answer = answer.await;
        cx.update(|cx| match answer {
            Ok(output) => {
                window::with_window(cx, |window, cx| then(output, window, cx));
            }
            Err(error) => {
                let text = window::explain(&error, cx);
                window::tell_error(&text, cx);
            }
        });
    })
    .detach();
}

/// Why a text cannot be saved, for the line under its field. `empty` is the key of what to say
/// about an empty one.
fn explain_text(problem: TextProblem, empty: &str, cx: &App) -> SharedString {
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
fn engine_name(engine: &EngineId) -> SharedString {
    if *engine == EngineId::ALIASMODE {
        "AliasMode".into()
    } else if *engine == EngineId::CAMOUCAT {
        "Camoucat".into()
    } else {
        engine.to_string().into()
    }
}

/// `AliasMode 159`: the part of the version people know.
fn browser(card: &ProfileCard) -> SharedString {
    let major = card.engine_version.split('.').next().unwrap_or_default();
    format!("{} {major}", engine_name(&card.engine)).into()
}
