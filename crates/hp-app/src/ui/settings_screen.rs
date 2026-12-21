//! The settings (07 §8): sections in a column on the left, rows from edge to edge on the
//! right. Every change applies at once.

use std::path::Path;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px,
};
use hp_domain::command::app::{AppAutostartGet, AppAutostartSet, AutostartView};
use hp_domain::command::system::{FolderKind, FolderUsage, StorageUsage};
use hp_domain::command::{Command, Request};
use hp_domain::error::CommandError;
use hp_domain::settings::{Language, LogLevel, Theme};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::cell_list::{CellList, ListItem, ListLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::search_field::SearchField;
use hp_ui::components::setting_row::{Note, SettingRow};
use hp_ui::components::switch::Switch;
use hp_ui::components::theme_picture::ThemePicture;
use hp_ui::{Icon, TextRole, TextStyled as _, ThemeMode, metrics, tokens};

use super::settings_store::{Setting, SettingsStore};
use super::sounds::{self, Sound};
use super::{Ui, i18n, shell, shortcuts, tray, window};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Look,
    Work,
    Storage,
    Diagnostics,
    About,
}

impl Part {
    pub const ALL: [Self; 5] = [
        Self::Look,
        Self::Work,
        Self::Storage,
        Self::Diagnostics,
        Self::About,
    ];

    fn name_key(self) -> &'static str {
        match self {
            Self::Look => "settings.look",
            Self::Work => "settings.work",
            Self::Storage => "settings.storage",
            Self::Diagnostics => "settings.diagnostics",
            Self::About => "settings.about",
        }
    }

    fn rows(self) -> &'static [Row] {
        match self {
            Self::Look => &[Row::Theme, Row::Language, Row::Sounds],
            Self::Work => &[Row::Autostart, Row::Closing, Row::Shortcuts],
            Self::Storage => &[Row::Folders],
            Self::Diagnostics => &[Row::VerboseLog, Row::Logs, Row::Report],
            Self::About => &[Row::Version, Row::License],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Theme,
    Language,
    Sounds,
    Autostart,
    Closing,
    Shortcuts,
    Folders,
    VerboseLog,
    Logs,
    Report,
    Version,
    License,
}

impl Row {
    fn title_key(self) -> &'static str {
        match self {
            Self::Theme => "settings.theme.title",
            Self::Language => "settings.language.title",
            Self::Sounds => "settings.sounds.title",
            Self::Autostart => "settings.autostart.title",
            Self::Closing => "settings.closing.title",
            Self::Shortcuts => "settings.shortcuts.title",
            Self::Folders => "settings.folder.data",
            Self::VerboseLog => "settings.verbose_log.title",
            Self::Logs => "settings.logs.title",
            Self::Report => "settings.report.title",
            Self::Version => "settings.version.title",
            Self::License => "settings.license.title",
        }
    }
}

pub struct SettingsScreen {
    list: FocusHandle,
    search: Entity<InputState>,
    /// `None` until the core has answered.
    autostart: Option<AutostartView>,
    autostart_refusal: Option<CommandError>,
    folders: Option<Vec<FolderUsage>>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text("settings.search", cx)));
        let settings = Ui::global(cx).settings.clone();
        let part = Ui::global(cx).settings_part.clone();
        let subscriptions = vec![
            cx.observe(&part, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.observe_in(&settings, window, |this, _, window, cx| {
                // The language may have changed, and the field keeps its own copy of the text.
                let placeholder = i18n::text("settings.search", cx);
                this.search.update(cx, |search, cx| {
                    search.set_placeholder(placeholder, window, cx);
                });
                cx.notify();
            }),
        ];
        Self::request_autostart(AppAutostartGet {}, cx);
        Self::measure_folders(cx);
        Self {
            list: cx.focus_handle(),
            search,
            autostart: None,
            autostart_refusal: None,
            folders: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn search(&self) -> &Entity<InputState> {
        &self.search
    }

    /// Asks about or changes the start with Windows; both answer with the state after it.
    fn request_autostart<R>(request: R, cx: &mut Context<Self>)
    where
        R: Request<Output = AutostartView> + Into<Command>,
    {
        let answer = Ui::global(cx).core.call(request);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| this.accept_autostart(answer, cx));
        })
        .detach();
    }

    fn accept_autostart(
        &mut self,
        answer: Result<AutostartView, CommandError>,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok(view) => {
                self.autostart = Some(view);
                self.autostart_refusal = None;
            }
            Err(error) => self.autostart_refusal = Some(error),
        }
        cx.notify();
    }

    fn measure_folders(cx: &mut Context<Self>) {
        let answer = Ui::global(cx).core.call(StorageUsage {});
        cx.spawn(async move |this, cx| match answer.await {
            Ok(usage) => {
                let _ = this.update(cx, |this, cx| {
                    this.folders = Some(usage.folders);
                    cx.notify();
                });
            }
            Err(e) => tracing::warn!(error = %e, "cannot measure the folders"),
        })
        .detach();
    }

    /// The rows to show: those of the open part, or whatever the search finds in all parts.
    fn wanted_rows(&self, cx: &App) -> Vec<Row> {
        let query = self.search.read(cx).value().trim().to_lowercase();
        if query.is_empty() {
            return Ui::global(cx).settings_part.read(cx).rows().to_vec();
        }
        Part::ALL
            .iter()
            .flat_map(|part| part.rows())
            .copied()
            .filter(|row| {
                i18n::text(row.title_key(), cx)
                    .to_lowercase()
                    .contains(&query)
            })
            .collect()
    }

    fn row(&self, row: Row, cx: &mut Context<Self>) -> Option<AnyElement> {
        let settings = Ui::global(cx).settings.clone();
        let problem = |setting, cx: &App| {
            let settings = settings.read(cx);
            let text = match (settings.refusal(setting), settings.correction(setting)) {
                (Some(error), _) => window::explain(error, cx),
                (None, Some(value)) => i18n::text_with("notice.corrected", "value", value, cx),
                (None, None) => return None,
            };
            Some(Note::Problem(text))
        };
        let title = i18n::text(row.title_key(), cx);
        Some(match row {
            Row::Theme => theme_row(title, problem(Setting::Theme, cx), cx),
            Row::Language => SettingRow::new(Icon::Language, title.clone())
                .note(problem(Setting::Language, cx))
                .child(languages(title, cx))
                .into_any_element(),
            Row::Sounds => SettingRow::new(Icon::Sound, title.clone())
                .note(problem(Setting::Sounds, cx))
                .child(switch(
                    "sounds",
                    title,
                    SettingsStore::read(cx).ui.sounds,
                    |on, cx| {
                        change(cx, |settings, cx| settings.set_sounds(on, cx));
                        if on {
                            sounds::play_anyway(Sound::Done, cx);
                        }
                    },
                ))
                .into_any_element(),
            Row::Autostart => return self.autostart_row(title, cx),
            Row::Closing => {
                let no_tray = (!tray::is_there(cx))
                    .then(|| Note::Problem(i18n::text("settings.closing.no_tray", cx)));
                SettingRow::new(Icon::Door, title.clone())
                    .note(problem(Setting::Closing, cx).or(no_tray))
                    .child(closings(title, cx))
                    .into_any_element()
            }
            Row::Shortcuts => SettingRow::new(Icon::Keyboard, title)
                .child(button(
                    "shortcuts",
                    "settings.shortcuts.show",
                    cx,
                    shortcuts::show,
                ))
                .into_any_element(),
            Row::Folders => self.folder_rows(cx),
            Row::VerboseLog => {
                let hint = Note::Plain(i18n::text("settings.verbose_log.hint", cx));
                let level = SettingsStore::read(cx).log.level;
                SettingRow::new(Icon::Journal, title.clone())
                    .note(problem(Setting::VerboseLog, cx).or(Some(hint)))
                    .child(switch(
                        "verbose-log",
                        title,
                        matches!(level, LogLevel::Debug | LogLevel::Trace),
                        |on, cx| change(cx, |settings, cx| settings.set_verbose_log(on, cx)),
                    ))
                    .into_any_element()
            }
            Row::Logs => folder_row(title, &Ui::global(cx).env.roots.logs(), None, cx),
            Row::Report => SettingRow::new(Icon::Copy, title)
                .child(button(
                    "copy-report",
                    "settings.report.copy",
                    cx,
                    shell::copy_report,
                ))
                .into_any_element(),
            Row::Version => SettingRow::new(Icon::Info, title)
                .note(Some(Note::Data(Ui::global(cx).env.full_version().into())))
                .into_any_element(),
            Row::License => SettingRow::new(Icon::License, title)
                .note(Some(Note::Data("MIT OR Apache-2.0".into())))
                .into_any_element(),
        })
    }

    /// Hidden where the program must leave no traces in Windows.
    fn autostart_row(&self, title: SharedString, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = self.autostart.filter(|view| view.available)?;
        let refusal = self
            .autostart_refusal
            .as_ref()
            .map(|error| Note::Problem(window::explain(error, cx)));
        let this = cx.entity();
        Some(
            SettingRow::new(Icon::Windows, title.clone())
                .note(refusal)
                .child(switch("autostart", title, view.enabled, move |on, cx| {
                    this.update(cx, |_, cx| {
                        Self::request_autostart(AppAutostartSet { enabled: on }, cx);
                    });
                }))
                .into_any_element(),
        )
    }

    fn folder_rows(&self, cx: &App) -> AnyElement {
        let Some(folders) = &self.folders else {
            return SettingRow::new(Icon::Folder, i18n::text("settings.folder.data", cx))
                .note(Some(Note::Plain(i18n::text(
                    "settings.folder.counting",
                    cx,
                ))))
                .into_any_element();
        };
        let rows = folders.iter().map(|folder| {
            let title = match folder.kind {
                FolderKind::Data => "settings.folder.data",
                FolderKind::Profiles => "settings.folder.profiles",
                FolderKind::Components => "settings.folder.components",
            };
            folder_row(
                i18n::text(title, cx),
                Path::new(&folder.path),
                Some(folder.bytes),
                cx,
            )
        });
        div().children(rows).into_any_element()
    }
}

impl Render for SettingsScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let searching = !self.search.read(cx).value().trim().is_empty();
        let wanted = self.wanted_rows(cx);
        let rows: Vec<AnyElement> = wanted
            .into_iter()
            .filter_map(|row| self.row(row, cx))
            .collect();
        let nothing = searching && rows.is_empty();
        let search = self.search.clone();
        let parts = CellList::new(
            "settings-parts",
            i18n::text("settings.sections", cx),
            ListLook::Column,
            &self.list,
            move |ix, window, cx| {
                show_part(Part::ALL[ix], cx);
                search.update(cx, |search, cx| search.set_value("", window, cx));
            },
        )
        .items(Part::ALL.iter().map(|part| ListItem {
            label: i18n::text(part.name_key(), cx),
            icon: None,
            keys: None,
        }))
        .current((!searching).then(|| part_index(*Ui::global(cx).settings_part.read(cx))));
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex_none()
                    .w(metrics::SIDE_LIST)
                    .border_r_1()
                    .border_color(t.line.cell)
                    .child(
                        div()
                            .h(metrics::PAGE_BAR)
                            .border_b_1()
                            .border_color(t.line.cell)
                            .child(SearchField::new(
                                &self.search,
                                i18n::text("settings.search", cx),
                            )),
                    )
                    .child(parts),
            )
            .child(
                div()
                    .id("settings-rows")
                    .flex_1()
                    .min_w_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .max_w(metrics::SETTINGS_WIDTH)
                            .min_h_full()
                            .border_r_1()
                            .border_color(t.line.cell)
                            .children(rows)
                            .when(nothing, |this| {
                                this.child(
                                    div()
                                        .p(metrics::CELL)
                                        .text_role(TextRole::Panel)
                                        .child(i18n::text("settings.nothing_found", cx)),
                                )
                            }),
                    ),
            )
    }
}

/// Opens a part of the settings.
pub fn show_part(part: Part, cx: &mut App) {
    Ui::global(cx)
        .settings_part
        .clone()
        .update(cx, |shown, cx| {
            *shown = part;
            cx.notify();
        });
}

fn part_index(part: Part) -> usize {
    Part::ALL
        .iter()
        .position(|&other| other == part)
        .unwrap_or_default()
}

/// Changes a setting through the store.
fn change(cx: &mut App, act: impl FnOnce(&mut SettingsStore, &mut Context<SettingsStore>)) {
    Ui::global(cx).settings.clone().update(cx, act);
}

fn theme_row(title: SharedString, refusal: Option<Note>, cx: &App) -> AnyElement {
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

fn languages(title: SharedString, cx: &App) -> Choices {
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

fn closings(title: SharedString, cx: &App) -> Choices {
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

fn switch(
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
fn button(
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

fn folder_row(title: SharedString, path: &Path, bytes: Option<u64>, cx: &App) -> AnyElement {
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
