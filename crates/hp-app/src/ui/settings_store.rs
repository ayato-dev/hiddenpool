//! The general settings as the interface sees them. A change goes to the core and shows only
//! after the core has saved it; a refused change leaves the old value and an explanation.

use std::collections::HashMap;

use gpui_kit::{App, Context};
use hp_domain::RouteId;
use hp_domain::command::settings::{GeneralSettingsView, SettingsGeneralGet, SettingsGeneralSet};
use hp_domain::error::CommandError;
use hp_domain::settings::{
    DirectPolicy, FileSettings, Language, LogLevel, ProfileListSettings, Settings, Theme,
    WindowPlacement,
};
use serde_json::{Value, json};

use super::Ui;
use super::core_link::CoreLink;

/// A setting on screen, to show a refusal next to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Setting {
    Theme,
    Language,
    Sounds,
    Closing,
    VerboseLog,
    Direct,
    Downloads,
    Bin,
    Copies,
    Updates,
}

pub struct SettingsStore {
    core: CoreLink,
    view: GeneralSettingsView,
    refused: HashMap<Setting, CommandError>,
}

impl SettingsStore {
    pub fn new(core: CoreLink, view: GeneralSettingsView) -> Self {
        Self {
            core,
            view,
            refused: HashMap::new(),
        }
    }

    /// The settings on screen now.
    pub fn read(cx: &App) -> &FileSettings {
        &Ui::global(cx).settings.read(cx).view.file
    }

    /// The half of the settings that is kept in the database.
    pub fn db(cx: &App) -> &Settings {
        &Ui::global(cx).settings.read(cx).view.db
    }

    /// Why the last change of `setting` did not go through.
    pub fn refusal(&self, setting: Setting) -> Option<&CommandError> {
        self.refused.get(&setting)
    }

    /// What `setting` was changed to because the file held a value that does not exist.
    pub fn correction(&self, setting: Setting) -> Option<&str> {
        let key = match setting {
            Setting::Theme => "ui.theme",
            Setting::Language => "ui.language",
            Setting::VerboseLog => "log.level",
            Setting::Sounds
            | Setting::Closing
            | Setting::Direct
            | Setting::Downloads
            | Setting::Bin
            | Setting::Copies
            | Setting::Updates => return None,
        };
        self.view
            .corrections
            .iter()
            .find(|fix| fix.key == key)
            .map(|fix| fix.value.as_str())
    }

    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.change(Setting::Theme, json!({ "ui": { "theme": theme } }), cx);
    }

    pub fn set_language(&mut self, language: Language, cx: &mut Context<Self>) {
        self.change(
            Setting::Language,
            json!({ "ui": { "language": language } }),
            cx,
        );
    }

    pub fn set_sounds(&mut self, on: bool, cx: &mut Context<Self>) {
        self.change(Setting::Sounds, json!({ "ui": { "sounds": on } }), cx);
    }

    /// `None` asks at every closing.
    pub fn set_keep_working(&mut self, keep: Option<bool>, cx: &mut Context<Self>) {
        self.change(
            Setting::Closing,
            json!({ "app": { "close_to_tray": keep } }),
            cx,
        );
    }

    pub fn set_verbose_log(&mut self, on: bool, cx: &mut Context<Self>) {
        let level = if on { LogLevel::Debug } else { LogLevel::Info };
        self.change(
            Setting::VerboseLog,
            json!({ "log": { "level": level } }),
            cx,
        );
    }

    pub fn remember_windows(&mut self, windows: &[WindowPlacement], cx: &mut Context<Self>) {
        self.save(None, in_file(json!({ "ui": { "windows": windows } })), cx);
    }

    pub fn set_profile_list(&mut self, list: &ProfileListSettings, cx: &mut Context<Self>) {
        self.save(None, in_file(json!({ "ui": { "profiles": list } })), cx);
    }

    pub fn set_direct_policy(&mut self, policy: DirectPolicy, cx: &mut Context<Self>) {
        self.change_db(
            Setting::Direct,
            json!({ "launch.direct_policy": policy }),
            cx,
        );
    }

    /// `None` downloads straight.
    pub fn set_download_route(&mut self, route: Option<RouteId>, cx: &mut Context<Self>) {
        self.change_db(
            Setting::Downloads,
            json!({ "network.app_route": route }),
            cx,
        );
    }

    /// How long profiles stay in the bin. `None`: until somebody empties it.
    pub fn set_bin_days(&mut self, days: Option<u16>, cx: &mut Context<Self>) {
        self.change_db(Setting::Bin, json!({ "trash.retention_days": days }), cx);
    }

    pub fn set_daily_copies(&mut self, on: bool, cx: &mut Context<Self>) {
        self.change_db(Setting::Copies, json!({ "backup.daily": on }), cx);
    }

    pub fn set_update_checks(&mut self, on: bool, cx: &mut Context<Self>) {
        self.change_db(Setting::Updates, json!({ "updates.auto_check": on }), cx);
    }

    /// Whether the person is to be asked about the driver for data in memory.
    pub fn offer_driver(&mut self, on: bool, cx: &mut Context<Self>) {
        let request = in_db(json!({ "launch.offer_driver": on }));
        self.save(None, request, cx);
    }

    fn change(&mut self, setting: Setting, patch: Value, cx: &mut Context<Self>) {
        self.save(Some(setting), in_file(patch), cx);
    }

    fn change_db(&mut self, setting: Setting, patch: Value, cx: &mut Context<Self>) {
        self.save(Some(setting), in_db(patch), cx);
    }

    /// `None`: it is kept without the person asking, and a refusal has no place on the screen.
    fn save(
        &mut self,
        setting: Option<Setting>,
        request: SettingsGeneralSet,
        cx: &mut Context<Self>,
    ) {
        let answer = self.core.call(request);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            // The store lives as long as the program; there is nobody to tell after its end.
            let _ = this.update(cx, |this, cx| {
                match (answer, setting) {
                    (Ok(view), setting) => {
                        setting.and_then(|setting| this.refused.remove(&setting));
                        this.accept(view);
                    }
                    (Err(error), Some(setting)) => {
                        this.refused.insert(setting, error);
                    }
                    (Err(error), None) => tracing::warn!(%error, "a setting is not kept"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the settings again: something outside the interface may have changed them.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let answer = self.core.call(SettingsGeneralGet {});
        cx.spawn(async move |this, cx| match answer.await {
            Ok(view) => {
                let _ = this.update(cx, |this, cx| {
                    if this.accept(view) {
                        cx.notify();
                    }
                });
            }
            Err(e) => tracing::warn!(error = %e, "cannot read the settings again"),
        })
        .detach();
    }

    /// Answers may overtake each other; an older one changes nothing.
    fn accept(&mut self, view: GeneralSettingsView) -> bool {
        let newer = view.revision > self.view.revision;
        if newer {
            self.view = view;
        }
        newer
    }
}

fn in_db(patch: Value) -> SettingsGeneralSet {
    SettingsGeneralSet {
        file: None,
        db: Some(patch),
    }
}

fn in_file(patch: Value) -> SettingsGeneralSet {
    SettingsGeneralSet {
        file: Some(patch),
        db: None,
    }
}
