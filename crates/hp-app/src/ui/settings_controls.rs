//! The controls of the settings page: what stands at the right end of a row.

use std::path::Path;

use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    div, px,
};
use hp_domain::RouteId;
use hp_domain::command::routes::PlacesBring;
use hp_domain::geo::GeoBaseState;
use hp_domain::settings::{DirectPolicy, Language, Theme};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::Problem;
use hp_ui::components::setting_row::{Note, SettingRow};
use hp_ui::components::spoken;
use hp_ui::components::switch::Switch;
use hp_ui::components::theme_picture::ThemePicture;
use hp_ui::{Icon, TextRole, TextStyled as _, ThemeMode, Tone, tokens};

use super::core_link::send;
use super::proxies::{self, pick};
use super::settings_store::SettingsStore;
use super::{Ui, engines, format, i18n, sites};

/// Changes a setting through the store.
pub fn change(cx: &mut App, act: impl FnOnce(&mut SettingsStore, &mut Context<SettingsStore>)) {
    Ui::global(cx).settings.clone().update(cx, act);
}

pub fn theme_row(title: SharedString, refusal: Option<Note>, cx: &App) -> AnyElement {
    let chosen = SettingsStore::read(cx).ui.theme;
    let choice = |theme: Theme, key: &str, modes: &[ThemeMode]| {
        Choice::new(i18n::text(key, cx), theme == chosen, move |_, cx| {
            change(cx, |settings, cx| settings.set_theme(theme, cx));
        })
        .picture(ThemePicture::new(modes.iter().copied()))
    };
    let (light, dark) = (ThemeMode::Light, ThemeMode::Dark);
    let choices = [
        choice(Theme::Light, "settings.theme.light", &[light]),
        choice(Theme::Dark, "settings.theme.dark", &[dark]),
        choice(Theme::System, "settings.theme.system", &[light, dark]),
    ];
    div()
        .flex_none()
        .p(px(14.))
        .child(
            div()
                .pb(px(14.))
                .text_role(TextRole::Name)
                .child(spoken(title.clone())),
        )
        .child(
            div()
                .flex()
                .child(Choices::new("theme", title, choices).wide()),
        )
        .children(refusal.map(|note| match note {
            Note::Plain(text) | Note::Data(text) | Note::Problem(text) => {
                div().pt(px(10.)).child(Problem::new(text))
            }
        }))
        .into_any_element()
}

pub fn languages(title: SharedString, cx: &App) -> Choices {
    let chosen = SettingsStore::read(cx).ui.language;
    let choice = |language: Language, key: &str| {
        Choice::new(i18n::text(key, cx), language == chosen, move |_, cx| {
            change(cx, |settings, cx| settings.set_language(language, cx));
        })
    };
    let choices = [
        choice(Language::Ru, "settings.language.ru"),
        choice(Language::En, "settings.language.en"),
        choice(Language::System, "settings.language.system"),
    ];
    Choices::new("language", title, choices)
}

pub fn closings(title: SharedString, cx: &App) -> Choices {
    let chosen = SettingsStore::read(cx).app.close_to_tray;
    let choice = |keep: Option<bool>, key: &str| {
        Choice::new(i18n::text(key, cx), keep == chosen, move |_, cx| {
            change(cx, |settings, cx| settings.set_keep_working(keep, cx));
        })
    };
    let choices = [
        choice(None, "settings.closing.ask"),
        choice(Some(true), "settings.closing.keep"),
        choice(Some(false), "settings.closing.quit"),
    ];
    Choices::new("closing", title, choices)
}

pub fn direct_policies(title: SharedString, cx: &App) -> Choices {
    let chosen = SettingsStore::db(cx).launch_direct_policy;
    let choice = |policy: DirectPolicy, key: &str| {
        Choice::new(i18n::text(key, cx), policy == chosen, move |_, cx| {
            change(cx, |settings, cx| settings.set_direct_policy(policy, cx));
        })
    };
    let choices = [
        choice(DirectPolicy::Ask, "settings.direct.ask"),
        choice(DirectPolicy::Allow, "settings.direct.allow"),
        choice(DirectPolicy::Deny, "settings.direct.deny"),
    ];
    Choices::new("direct-policy", title, choices)
}

/// How long profiles stay in the bin.
pub fn bin_days(title: SharedString, cx: &App) -> Choices {
    let chosen = SettingsStore::db(cx).trash_retention_days;
    let choice = |days: Option<u16>, key: &str| {
        Choice::new(i18n::text(key, cx), days == chosen, move |_, cx| {
            change(cx, |settings, cx| settings.set_bin_days(days, cx));
        })
    };
    let choices = [
        choice(Some(7), "settings.bin.week"),
        choice(Some(30), "settings.bin.month"),
        choice(Some(90), "settings.bin.months"),
        choice(None, "settings.bin.never"),
    ];
    Choices::new("bin-days", title, choices)
}

/// Whether profiles without a proxy go past the filters of the provider.
pub fn filters_row(title: SharedString, refusal: Option<Note>, cx: &App) -> AnyElement {
    let hint = Note::Plain(i18n::text("settings.filters.hint", cx));
    let is_on = SettingsStore::db(cx).network_past_filters;
    let turn = |on, cx: &mut App| {
        change(cx, |settings, cx| settings.set_past_filters(on, cx));
    };
    SettingRow::new(Icon::LockOpen, Tone::Rose, title.clone())
        .note(refusal.or(Some(hint)))
        .child(button("sites", "settings.filters.check", cx, sites::open))
        .child(switch("past-filters", title, is_on, turn))
        .into_any_element()
}

/// The proxy the program itself downloads through.
pub fn download_route(cx: &App) -> impl IntoElement {
    let chosen = SettingsStore::db(cx).network_app_route;
    let current = chosen.unwrap_or(RouteId::DIRECT);
    let field = proxies::field("download-route", current, cx, move |window, cx| {
        let take = |routes: Vec<RouteId>, _: &mut Window, cx: &mut App| {
            let route = routes.first().copied().filter(|id| *id != RouteId::DIRECT);
            change(cx, |settings, cx| settings.set_download_route(route, cx));
        };
        pick::open(Some(current), take, window, cx);
    });
    div().flex().flex_none().w(px(260.)).child(field)
}

/// The base that tells where addresses are, and what has become of it.
pub fn places_row(title: SharedString, cx: &App) -> AnyElement {
    let plain = |key: &str| Note::Plain(i18n::text(key, cx));
    let row = SettingRow::new(Icon::Globe, Tone::Mint, title);
    match Ui::global(cx).proxies.read(cx).places() {
        GeoBaseState::Missing => row.note(Some(plain("settings.places.none"))),
        GeoBaseState::Downloading { total: 0, .. } => {
            row.note(Some(plain("proxies.places.begins")))
        }
        GeoBaseState::Downloading { done, total } => {
            let size = |bytes| i18n::file_size(bytes, cx);
            let (done_text, total_text) = (size(*done), size(*total));
            let values = [("done", &*done_text), ("total", &*total_text)];
            let text = i18n::locale(cx).fill("engines.downloading", &values);
            row.note(Some(Note::Plain(text.into())))
                .progress(Some(format::share(*done, *total)))
        }
        GeoBaseState::Ready { month } => {
            let text = i18n::text_with(
                "settings.places.ready",
                "month",
                &format::month(month, cx),
                cx,
            );
            row.note(Some(Note::Plain(text)))
        }
        GeoBaseState::Failed { problem } => row
            .note(Some(Note::Problem(engines::explain(*problem, cx))))
            .child(button(
                "places-again",
                "proxies.places.again",
                cx,
                |_, cx| send(PlacesBring {}, cx, |_, _, _| {}),
            )),
    }
    .into_any_element()
}

pub fn switch(
    id: &'static str,
    name: SharedString,
    on: bool,
    on_change: impl Fn(bool, &mut App) + 'static,
) -> impl IntoElement {
    Switch::new(id, name, on, move |on, _, cx| on_change(on, cx))
}

/// The button at the right end of a row.
pub fn button(
    id: impl Into<gpui_kit::ElementId>,
    label_key: &str,
    cx: &App,
    on_press: impl Fn(&mut Window, &mut App) + 'static,
) -> Action {
    let label = i18n::text(label_key, cx);
    Action::new(id, label, ActionLook::Quiet, on_press).small()
}

pub fn folder_row(
    title: SharedString,
    path: &Path,
    problem: Option<Note>,
    size: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    let shown = path.display().to_string();
    let id = SharedString::from(format!("open-{shown}"));
    let path = path.to_path_buf();
    SettingRow::new(Icon::Folder, Tone::Peach, title)
        .note(problem.or(Some(Note::Data(shown.into()))))
        .children(size.map(|size| {
            div()
                .flex_none()
                .text_role(TextRole::Body)
                .text_color(tokens(cx).text.secondary)
                .child(spoken(size))
        }))
        .child(button(id, "settings.folder.open", cx, move |_, cx| {
            cx.open_with_system(&path);
        }))
        .into_any_element()
}
