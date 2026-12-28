//! The section "Profiles" (07 §3).

pub mod broken;
mod build;
mod create;
mod details;
mod device;
pub mod entries;
mod fingerprint;
pub mod gate;
mod labels;
#[cfg(all(test, feature = "test-support"))]
mod memory_tests;
mod models;
pub mod opening;
pub mod password;
#[cfg(all(test, feature = "test-support"))]
mod password_tests;
mod picture;
mod presets;
mod purge;
mod rows;
mod screen;
mod store;
#[cfg(all(test, feature = "test-support"))]
mod tests;
pub mod undo;
mod view;

use gpui_kit::{
    App, Div, Hsla, IntoElement, ParentElement as _, Pixels, SharedString, Styled as _, div, px,
};
use hp_domain::profile::{EngineId, LabelColor, ProfileCard, Shape};
use hp_domain::query::edit::filter;
use hp_domain::text::TextProblem;
use hp_ui::components::list_row::lines;
use hp_ui::components::spoken;
use hp_ui::theme::Labels;
use hp_ui::{
    Figure, Logo, LogoPicture, Picture, TextRole, TextStyled as _, ThemeMode, metrics, tokens,
};

use super::core_link::send;
use super::section::{self, Section};
use super::{Ui, i18n};

pub use details::chosen;
#[cfg(feature = "test-support")]
pub use presets::edit as edit_presets;
#[cfg(feature = "test-support")]
pub use purge::ask as ask_to_purge;
pub use screen::ProfilesScreen;
#[cfg(all(test, feature = "test-support"))]
pub use store::Lists;
pub use store::{Changed, ProfilesStore};

/// The choice of a picture, with one chosen.
#[cfg(feature = "test-support")]
pub fn pretend_picture(window: &mut gpui_kit::Window, cx: &mut App) {
    let present = hp_domain::profile::Picture {
        shape: Shape::Megaphone,
        color: LabelColor::Orange,
    };
    picture::open("mail".into(), Some(present), |_, _, _| {}, window, cx);
}

/// The window for a fingerprint from elsewhere, with one in it.
#[cfg(feature = "test-support")]
pub fn pretend_paste(window: &mut gpui_kit::Window, cx: &mut App) {
    let id = entries::lists(cx).profiles.first().map(|card| card.id);
    if let Some(id) = id {
        fingerprint::pretend_paste(id, window, cx);
    }
}

/// The window that gives a preset its name.
#[cfg(feature = "test-support")]
pub fn pretend_preset(window: &mut gpui_kit::Window, cx: &mut App) {
    let id = entries::lists(cx).profiles.first().map(|card| card.id);
    if let Some(id) = id {
        presets::save(presets::Source::Profile(id), window, cx);
    }
}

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

/// The same in both themes, and so outside the windows too.
pub fn label_color(color: LabelColor) -> Hsla {
    let Labels {
        gray,
        green,
        blue,
        plum,
        red,
        orange,
        yellow,
        brown,
    } = ThemeMode::Light.tokens().label;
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

/// The browsers a profile can have.
const ENGINES: [EngineId; 2] = [EngineId::ALIASMODE, EngineId::CAMOUCAT];

/// Between the logo of a browser and its name.
const BROWSER_SPACE: Pixels = px(10.);

/// The browser an engine is, by the name everybody knows. The makers of the engines are named
/// on the page of the browsers.
pub fn engine_name(engine: &EngineId) -> SharedString {
    if *engine == EngineId::ALIASMODE {
        "Chrome".into()
    } else if *engine == EngineId::CAMOUCAT {
        "Firefox".into()
    } else {
        engine.to_string().into()
    }
}

pub fn engine_logo(engine: &EngineId) -> Option<Logo> {
    if *engine == EngineId::ALIASMODE {
        Some(Logo::Chrome)
    } else if *engine == EngineId::CAMOUCAT {
        Some(Logo::Firefox)
    } else {
        None
    }
}

/// The browser and, under it, the device it passes for. A dense row has room for one line, and
/// the logo alone tells the browser there.
pub fn browser_of(card: &ProfileCard, dense: bool, cx: &App) -> impl IntoElement + use<> {
    let device = div().truncate().child(device::name(card.device, cx));
    if dense {
        return beside_logo(&card.engine, device);
    }
    let device = device
        .text_role(TextRole::Small)
        .text_color(tokens(cx).text.tertiary);
    let name = div().truncate().child(engine_name(&card.engine));
    beside_logo(&card.engine, lines(name, Some(device)))
}

/// The logo and the name of the browser, side by side.
pub fn browser(engine: &EngineId) -> impl IntoElement + use<> {
    beside_logo(engine, div().truncate().child(spoken(engine_name(engine))))
}

fn beside_logo(engine: &EngineId, words: impl IntoElement) -> Div {
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(BROWSER_SPACE)
        .children(engine_logo(engine).map(|logo| LogoPicture::new(logo, metrics::LOGO)))
        .child(words)
}

/// What the person knows the profile by: the picture they have chosen, or its beast.
pub fn picture(card: &ProfileCard) -> Picture {
    let id = card.id.to_string();
    match card.picture {
        Some(chosen) => Picture::chosen(figure(chosen.shape), label_color(chosen.color), &id),
        None => Picture::from_id(&id),
    }
}

fn figure(shape: Shape) -> Figure {
    match shape {
        Shape::Cat => Figure::Cat,
        Shape::Sprout => Figure::Sprout,
        Shape::Horns => Figure::Horns,
        Shape::Crown => Figure::Crown,
        Shape::Hare => Figure::Hare,
        Shape::Mail => Figure::Mail,
        Shape::Cart => Figure::Cart,
        Shape::Megaphone => Figure::Megaphone,
        Shape::Coin => Figure::Coin,
        Shape::Chat => Figure::Chat,
        Shape::Star => Figure::Star,
        Shape::Heart => Figure::Heart,
        Shape::Bolt => Figure::Bolt,
        Shape::Game => Figure::Game,
        Shape::Music => Figure::Music,
        Shape::Camera => Figure::Camera,
        Shape::House => Figure::House,
        Shape::Globe => Figure::Globe,
    }
}

/// Opens the page of the profiles with those whose `field` of the search has exactly this name.
pub fn show_with(field: &str, name: &str, cx: &mut App) {
    let query = filter(field, name);
    section::open(Section::Profiles, cx);
    let wanted = Ui::global(cx).wanted_profiles.clone();
    wanted.update(cx, |wanted, cx| {
        *wanted = Some(query);
        cx.notify();
    });
}
