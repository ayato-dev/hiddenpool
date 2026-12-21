//! The controls of the settings page: what stands at the right end of a row.

use std::path::Path;

use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    div, px,
};
use hp_domain::settings::{Language, Theme};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::setting_row::{Note, SettingRow};
use hp_ui::components::switch::Switch;
use hp_ui::components::theme_picture::ThemePicture;
use hp_ui::{Icon, TextRole, TextStyled as _, ThemeMode, metrics, tokens};

use super::settings_store::SettingsStore;
use super::{Ui, i18n};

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
        .child(
            div()
                .flex()
                .h(px(157.))
                .border_b_1()
                .border_color(tokens(cx).line.cell)
                .child(Choices::new("theme", title.clone(), choices).wide()),
        )
        .children(refusal.map(|note| SettingRow::new(Icon::Palette, title).note(Some(note))))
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

pub fn switch(
    id: &'static str,
    name: SharedString,
    on: bool,
    on_change: impl Fn(bool, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .px(metrics::CELL)
        .child(Switch::new(id, name, on, move |on, _, cx| {
            on_change(on, cx);
        }))
}

/// The cell at the right end of a row.
pub fn button(
    id: impl Into<gpui_kit::ElementId>,
    label_key: &str,
    cx: &App,
    on_press: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .flex_none()
        .w(px(156.))
        .border_l_1()
        .border_color(tokens(cx).line.cell)
        .child(Action::new(
            id,
            i18n::text(label_key, cx),
            ActionLook::Quiet,
            on_press,
        ))
}

pub fn folder_row(title: SharedString, path: &Path, bytes: Option<u64>, cx: &App) -> AnyElement {
    let shown = path.display().to_string();
    let id = SharedString::from(format!("open-{shown}"));
    let path = path.to_path_buf();
    SettingRow::new(Icon::Folder, title)
        .note(Some(Note::Data(shown.into())))
        .children(bytes.map(|bytes| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .px(metrics::CELL_SMALL)
                .text_role(TextRole::Body)
                .text_color(tokens(cx).text.secondary)
                .child(i18n::file_size(bytes, cx))
        }))
        .child(button(id, "settings.folder.open", cx, move |_, cx| {
            cx.open_with_system(&path);
        }))
        .into_any_element()
}
