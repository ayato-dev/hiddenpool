//! The settings (07 §8): tabs, and rows with the sign of what they are about. Every change
//! applies at once.

use std::path::{Path, PathBuf};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px,
};
use hp_domain::command::app::{AppAutostartGet, AppAutostartSet, AutostartView};
use hp_domain::command::system::{FolderKind, FolderUsage, StorageUsage};
use hp_domain::command::{Command, Request};
use hp_domain::error::CommandError;
use hp_domain::settings::LogLevel;
use hp_ui::components::places::{Place, Places, PlacesLook};
use hp_ui::components::search_field::SearchField;
use hp_ui::components::setting_row::{Note, SettingRow};
use hp_ui::{Icon, TextRole, TextStyled as _, Tone, metrics, tokens};

use super::page_head::page_head;
use super::section::Section;
use super::settings_controls::{
    bin_days, button, change, closings, direct_policies, download_route, folder_row, languages,
    places_row, switch, theme_row,
};
use super::settings_store::{Setting, SettingsStore};
use super::sounds::{self, Sound};
use super::{Ui, copies, i18n, shell, shortcuts, updates, window};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Look,
    Work,
    Network,
    Storage,
    Diagnostics,
    About,
}

impl Part {
    pub const ALL: [Self; 6] = [
        Self::Look,
        Self::Work,
        Self::Network,
        Self::Storage,
        Self::Diagnostics,
        Self::About,
    ];

    fn name_key(self) -> &'static str {
        match self {
            Self::Look => "settings.look",
            Self::Work => "settings.work",
            Self::Network => "settings.network",
            Self::Storage => "settings.storage",
            Self::Diagnostics => "settings.diagnostics",
            Self::About => "settings.about",
        }
    }

    fn rows(self) -> &'static [Row] {
        match self {
            Self::Look => &[Row::Theme, Row::Language, Row::Sounds],
            Self::Work => &[Row::Autostart, Row::Closing, Row::Shortcuts],
            Self::Network => &[Row::Direct, Row::Downloads, Row::Places],
            Self::Storage => &[Row::Copies, Row::Restore, Row::Bin, Row::Folders],
            Self::Diagnostics => &[Row::VerboseLog, Row::Logs, Row::Report],
            Self::About => &[
                Row::Version,
                Row::Updates,
                Row::License,
                Row::Data,
                Row::Programs,
                #[cfg(target_os = "macos")]
                Row::Removal,
            ],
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
    Direct,
    Downloads,
    Places,
    Copies,
    Restore,
    Bin,
    Folders,
    VerboseLog,
    Logs,
    Report,
    Version,
    Updates,
    License,
    /// Whom the licenses of the data want to be named.
    Data,
    /// Programs of others that come when they are needed.
    Programs,
    /// Windows has its own page for this.
    #[cfg(target_os = "macos")]
    Removal,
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
            Self::Direct => "settings.direct.title",
            Self::Downloads => "settings.downloads.title",
            Self::Places => "settings.places.title",
            Self::Copies => "settings.copies.title",
            Self::Restore => "settings.restore.title",
            Self::Bin => "settings.bin.title",
            Self::Folders => "settings.folder.data",
            Self::VerboseLog => "settings.verbose_log.title",
            Self::Logs => "settings.logs.title",
            Self::Report => "settings.report.title",
            Self::Version => "settings.version.title",
            Self::Updates => "settings.updates.title",
            Self::License => "settings.license.title",
            Self::Data => "settings.data.title",
            Self::Programs => "settings.programs.title",
            #[cfg(target_os = "macos")]
            Self::Removal => "settings.removal.title",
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
    /// The licenses of everybody whose work is in the program, when their file came with it.
    licenses: Option<PathBuf>,
    /// `false`: it was built here and runs from its sources.
    #[cfg(target_os = "macos")]
    can_be_removed: bool,
    _subscriptions: Vec<Subscription>,
}

impl SettingsScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text("settings.search", cx)));
        let settings = Ui::global(cx).settings.clone();
        let part = Ui::global(cx).settings_part.clone();
        let section = Ui::global(cx).section.clone();
        let proxies = Ui::global(cx).proxies.clone();
        let subscriptions = vec![
            // The proxy for downloads and the map of addresses are shown here too.
            cx.observe(&proxies, |_, _, cx| cx.notify()),
            cx.observe(&part, |_, _, cx| {
                Self::refresh(cx);
                cx.notify();
            }),
            cx.observe(&section, |_, _, cx| Self::refresh(cx)),
            cx.observe(&Ui::global(cx).updates.clone(), |_, _, cx| cx.notify()),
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
        let exe = &Ui::global(cx).env.exe;
        let licenses = hp_platform::desktop::beside(exe, "THIRD_PARTY_LICENSES.txt");
        Self {
            list: cx.focus_handle(),
            search,
            autostart: None,
            autostart_refusal: None,
            folders: None,
            licenses: Some(licenses).filter(|file| file.is_file()),
            #[cfg(target_os = "macos")]
            can_be_removed: hp_platform::desktop::bundle_of(exe).is_some(),
            _subscriptions: subscriptions,
        }
    }

    pub fn search(&self) -> &Entity<InputState> {
        &self.search
    }

    /// Asks again for what may have changed outside the program since the page was last open.
    fn refresh(cx: &mut Context<Self>) {
        let ui = Ui::global(cx);
        if *ui.section.read(cx) != Section::Settings {
            return;
        }
        match *ui.settings_part.read(cx) {
            Part::Work => Self::request_autostart(AppAutostartGet {}, cx),
            Part::Storage => Self::measure_folders(cx),
            Part::Look | Part::Network | Part::Diagnostics | Part::About => {}
        }
    }

    /// Asks about or changes the start with Windows; both answer with the state after it.
    fn request_autostart<R>(request: R, cx: &mut Context<Self>)
    where
        R: Request<Output = AutostartView> + Into<Command>,
    {
        let answer = Ui::global(cx).core.call(request);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            // The page goes with the window; then nobody waits for the answer.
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
            Row::Language => SettingRow::new(Icon::Language, Tone::Sky, title.clone())
                .note(problem(Setting::Language, cx))
                .child(languages(title, cx))
                .into_any_element(),
            Row::Sounds => SettingRow::new(Icon::Sound, Tone::Rose, title.clone())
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
                let no_tray = (!window::can_come_back(cx))
                    .then(|| Note::Problem(i18n::text("settings.closing.no_tray", cx)));
                SettingRow::new(Icon::Door, Tone::Peach, title.clone())
                    .note(problem(Setting::Closing, cx).or(no_tray))
                    .child(closings(title, cx))
                    .into_any_element()
            }
            Row::Shortcuts => SettingRow::new(Icon::Keyboard, Tone::Lilac, title)
                .child(button(
                    "shortcuts",
                    "settings.shortcuts.show",
                    cx,
                    shortcuts::show,
                ))
                .into_any_element(),
            Row::Direct => SettingRow::new(Icon::Door, Tone::Lilac, title.clone())
                .note(problem(Setting::Direct, cx))
                .child(direct_policies(title, cx))
                .into_any_element(),
            Row::Downloads => {
                let is_proxied = SettingsStore::db(cx).network_app_route.is_some();
                let hint =
                    is_proxied.then(|| Note::Plain(i18n::text("settings.downloads.hint", cx)));
                SettingRow::new(Icon::Download, Tone::Sky, title)
                    .note(problem(Setting::Downloads, cx).or(hint))
                    .child(download_route(cx))
                    .into_any_element()
            }
            Row::Places => places_row(title, cx),
            Row::Copies => {
                let hint = Note::Plain(i18n::text("settings.copies.hint", cx));
                SettingRow::new(Icon::Copy, Tone::Teal, title.clone())
                    .note(problem(Setting::Copies, cx).or(Some(hint)))
                    .child(switch(
                        "daily-copies",
                        title,
                        SettingsStore::db(cx).backup_daily,
                        |on, cx| change(cx, |settings, cx| settings.set_daily_copies(on, cx)),
                    ))
                    .into_any_element()
            }
            Row::Restore => SettingRow::new(Icon::Undo, Tone::Lilac, title)
                .child(button(
                    "restore-copy",
                    "settings.restore.choose",
                    cx,
                    copies::choose,
                ))
                .into_any_element(),
            Row::Bin => SettingRow::new(Icon::Bin, Tone::Rose, title.clone())
                .note(problem(Setting::Bin, cx))
                .child(bin_days(title, cx))
                .into_any_element(),
            Row::Folders => self.folder_rows(cx),
            Row::VerboseLog => {
                let hint = Note::Plain(i18n::text("settings.verbose_log.hint", cx));
                let level = SettingsStore::read(cx).log.level;
                SettingRow::new(Icon::Journal, Tone::Sand, title.clone())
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
            Row::Report => SettingRow::new(Icon::Copy, Tone::Sky, title)
                .child(button(
                    "copy-report",
                    "settings.report.copy",
                    cx,
                    shell::copy_report,
                ))
                .into_any_element(),
            Row::Version => updates::row(title, cx),
            Row::Updates => {
                if !updates::is_possible(cx) {
                    return None;
                }
                SettingRow::new(Icon::Up, Tone::Mint, title.clone())
                    .note(problem(Setting::Updates, cx))
                    .child(switch(
                        "update-checks",
                        title,
                        SettingsStore::db(cx).updates_auto_check,
                        |on, cx| change(cx, |settings, cx| settings.set_update_checks(on, cx)),
                    ))
                    .into_any_element()
            }
            Row::License => self.license_row(title, cx),
            Row::Programs => SettingRow::new(Icon::Download, Tone::Sky, title)
                .note(Some(Note::Data(
                    "AliasMode (GPL-3.0), Camoucat (MPL-2.0), Xray (MPL-2.0), Tor (BSD-3-Clause), \
                     lyrebird (BSD-2-Clause)"
                        .into(),
                )))
                .into_any_element(),
            Row::Data => SettingRow::new(Icon::Globe, Tone::Mint, title)
                .note(Some(Note::Data(
                    "IP Geolocation by DB-IP (CC BY 4.0), © OpenStreetMap contributors (ODbL)"
                        .into(),
                )))
                .into_any_element(),
            #[cfg(target_os = "macos")]
            Row::Removal => {
                return self.can_be_removed.then(|| super::removal::row(title, cx));
            }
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
            SettingRow::new(Icon::Windows, Tone::Sky, title.clone())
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
            return SettingRow::new(
                Icon::Folder,
                Tone::Peach,
                i18n::text("settings.folder.data", cx),
            )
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

impl SettingsScreen {
    /// The license of the program, and those of the others.
    fn license_row(&self, title: SharedString, cx: &App) -> AnyElement {
        let others = self.licenses.clone().map(|file| {
            button("licenses", "settings.license.others", cx, move |_, cx| {
                cx.open_with_system(&file);
            })
        });
        SettingRow::new(Icon::License, Tone::Peach, title)
            .note(Some(Note::Data("MIT OR Apache-2.0".into())))
            .children(others)
            .into_any_element()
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
        let parts = Places::new(
            "settings-parts",
            i18n::text("settings.sections", cx),
            PlacesLook::Tabs,
            &self.list,
            move |ix, window, cx| {
                show_part(Part::ALL[ix], cx);
                search.update(cx, |search, cx| search.set_value("", window, cx));
            },
        )
        .items(Part::ALL.iter().map(|part| Place {
            label: i18n::text(part.name_key(), cx),
            ..Place::default()
        }))
        .current((!searching).then(|| part_index(*Ui::global(cx).settings_part.read(cx))));
        let name = i18n::text("settings.search", cx);
        let search = div()
            .flex()
            .flex_none()
            .w(px(250.))
            .child(SearchField::new(&self.search, name));
        let content = if nothing {
            div()
                .p(px(18.))
                .text_role(TextRole::Heading)
                .child(i18n::text("settings.nothing_found", cx))
        } else {
            div().children(rows)
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(metrics::GAP)
            .child(page_head(Section::Settings, None, cx).child(search))
            .child(div().flex().flex_none().child(parts))
            .child(
                div()
                    .id("settings-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        content
                            .p(metrics::ISLAND_SPACE)
                            .rounded(metrics::RADIUS_ISLAND)
                            .bg(t.bg.island),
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
