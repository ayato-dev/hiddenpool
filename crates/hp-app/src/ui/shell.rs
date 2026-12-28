//! What the window shows: the menu with the sections and the page of the open one (07 §2.1).

use std::path::PathBuf;

use gpui_kit::base::active_focus_trap;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::InputState;
#[cfg(not(target_os = "macos"))]
use gpui_kit::deferred;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, ExternalPaths, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Task, Window, div, px,
};
use hp_domain::command::system::SystemReport;
use hp_domain::settings::Theme;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::banner::Banner;
use hp_ui::components::line_button::LineButton;
use hp_ui::components::places::{Place, Places, PlacesLook, menu_line};
use hp_ui::components::toast::{self, ToastAnnouncer, ToastKind};
use hp_ui::components::window_bar::drags_window;
#[cfg(not(target_os = "macos"))]
use hp_ui::components::{
    WINDOW_LAYER,
    window_bar::{CaptionNames, WindowButtons},
};
use hp_ui::{Icon, Mark, TextRole, TextStyled as _, ThemeMode, metrics, motion, theme, tokens};

use super::actions::{
    CopyReport, FocusSearch, LockProfiles, NextRegion, OpenAgents, OpenEngines, OpenExtensions,
    OpenFile, OpenPalette, OpenProfiles, OpenRoutes, OpenSettings, Quit, ShowShortcuts, StopAgents,
    SwitchTheme, keys_of,
};
use super::agents::{AgentsScreen, asks};
use super::core_link::send;
use super::engines::EnginesScreen;
use super::extensions::ExtensionsScreen;
use super::profiles::{ProfilesScreen, password};
use super::proxies::ProxiesScreen;
use super::section::{self, Section};
use super::settings_screen::SettingsScreen;
use super::sounds::{self, Sound};
use super::{Ui, appearance, i18n, palette, shortcuts, transfer, updates, window};

pub struct Shell {
    /// Belongs to the line of the open section.
    menu: FocusHandle,
    page: FocusHandle,
    settings: Entity<SettingsScreen>,
    profiles: Entity<ProfilesScreen>,
    engines: Entity<EnginesScreen>,
    proxies: Entity<ProxiesScreen>,
    extensions: Entity<ExtensionsScreen>,
    agents: Entity<AgentsScreen>,
    /// Waits for the window to settle before its place is saved.
    settling: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let section = Ui::global(cx).section.clone();
        let notes = Ui::global(cx).notes.clone();
        let subscriptions = vec![
            cx.observe_in(&section, window, |this, _, window, cx| {
                name_window(window, cx);
                // The page that had the keyboard is gone; its keys belong to the new one. A dialog
                // over the pages keeps them.
                if !this.menu.is_focused(window) && !window.has_active_dialog(cx) {
                    window.focus(&this.home(cx), cx);
                }
                cx.notify();
            }),
            cx.observe(&notes, |_, _, cx| cx.notify()),
            // Their questions are over every page.
            cx.observe(&Ui::global(cx).agents.clone(), |_, _, cx| cx.notify()),
            cx.observe(&Ui::global(cx).profiles.clone(), |_, _, cx| cx.notify()),
            cx.observe(&Ui::global(cx).transfer.clone(), |_, _, cx| cx.notify()),
            cx.observe(&Ui::global(cx).updates.clone(), |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |_, _, cx| appearance::follow(cx)),
            cx.observe_window_bounds(window, |this, _, cx| {
                this.settling = window::remember_place(cx);
            }),
            // What had the focus went away: with its section, or with a page of a window that is
            // still open and keeps the keyboard.
            cx.on_focus_lost(window, |this, window, cx| {
                let around = window.focus_lost_restore_target(cx);
                let around = around.filter(|around| *around != this.page);
                window.focus(&around.unwrap_or_else(|| this.home(cx)), cx);
            }),
        ];
        name_window(window, cx);
        cx.defer_in(window, |_, window, cx| tell_about_crash(window, cx));
        // Keys go to what has the focus: without any, no shortcut would work.
        let shell = Self {
            menu: cx.focus_handle(),
            page: cx.focus_handle(),
            settings: cx.new(|cx| SettingsScreen::new(window, cx)),
            profiles: cx.new(|cx| ProfilesScreen::new(window, cx)),
            engines: cx.new(|cx| EnginesScreen::new(window, cx)),
            proxies: cx.new(|cx| ProxiesScreen::new(window, cx)),
            extensions: cx.new(|cx| ExtensionsScreen::new(window, cx)),
            agents: cx.new(|cx| AgentsScreen::new(window, cx)),
            settling: Task::ready(()),
            _subscriptions: subscriptions,
        };
        window.focus(&shell.home(cx), cx);
        shell
    }

    #[cfg(feature = "test-support")]
    pub fn profiles(&self) -> &Entity<ProfilesScreen> {
        &self.profiles
    }

    #[cfg(feature = "test-support")]
    pub fn proxies(&self) -> &Entity<ProxiesScreen> {
        &self.proxies
    }

    #[cfg(feature = "test-support")]
    pub fn extensions(&self) -> &Entity<ExtensionsScreen> {
        &self.extensions
    }

    #[cfg(feature = "test-support")]
    pub fn agents(&self) -> &Entity<AgentsScreen> {
        &self.agents
    }

    /// What has the focus when nothing else does.
    fn home(&self, cx: &App) -> FocusHandle {
        match *Ui::global(cx).section.read(cx) {
            Section::Profiles => self.profiles.read(cx).home().clone(),
            Section::Routes => self.proxies.read(cx).home().clone(),
            Section::Extensions => self.extensions.read(cx).home().clone(),
            Section::Agents => self.agents.read(cx).home().clone(),
            _ => self.page.clone(),
        }
    }

    /// `F6`: from the menu to the page and back.
    fn next_region(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if active_focus_trap(window, cx).is_some() {
            return;
        }
        if self.page.contains_focused(window, cx) {
            window.focus(&self.menu, cx);
        } else {
            window.focus(&self.page, cx);
            window.focus_next(cx);
        }
    }

    fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The search lies under whatever window is open.
        if active_focus_trap(window, cx).is_some() {
            return;
        }
        match *Ui::global(cx).section.read(cx) {
            Section::Settings => {
                let search: Entity<InputState> = self.settings.read(cx).search().clone();
                search.update(cx, |search, cx| search.focus(window, cx));
            }
            Section::Profiles => {
                let profiles = self.profiles.clone();
                profiles.update(cx, |profiles, cx| profiles.focus_search(window, cx));
            }
            Section::Routes => {
                let proxies = self.proxies.clone();
                proxies.update(cx, |proxies, cx| proxies.focus_search(window, cx));
            }
            Section::Extensions => {
                let extensions = self.extensions.clone();
                extensions.update(cx, |extensions, cx| extensions.focus_search(window, cx));
            }
            Section::Engines | Section::Agents => {}
        }
    }

    /// What is thrown anywhere on the window. Profiles in a file are taken on every page, and the
    /// rest is for the page that is open.
    fn take_files(&self, files: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let ours = files.iter().find(|file| transfer::is_ours(file));
        match *Ui::global(cx).section.read(cx) {
            Section::Routes if ours.is_none() => {
                let files = files.to_vec();
                let proxies = self.proxies.clone();
                proxies.update(cx, |proxies, cx| proxies.take_files(files, window, cx));
            }
            Section::Extensions if ours.is_none() => {
                let sources = files.iter().map(|file| file.display().to_string());
                let (sources, extensions) = (sources.collect(), self.extensions.clone());
                extensions.update(cx, |extensions, cx| extensions.take(sources, window, cx));
            }
            // Its window tells when there are no profiles in a file.
            _ => {
                if let Some(file) = ours.or(files.first()) {
                    transfer::open_file(file.clone(), window, cx);
                }
            }
        }
    }

    /// The same on every page: the mark, the sections and, at the bottom, the theme.
    fn menu(&self, window: &Window, cx: &App) -> impl IntoElement {
        let t = tokens(cx);
        let ui = Ui::global(cx);
        let current = *ui.section.read(cx);
        let working = ui.profiles.read(cx).lists().open_count();
        let working = (working > 0).then(|| i18n::number(working, cx).into());
        let sections = Places::new(
            "sections",
            i18n::text("section.region", cx),
            PlacesLook::Menu,
            &self.menu,
            |ix, _, cx| section::open(Section::ALL[ix], cx),
        )
        .items(Section::ALL.map(|section| Place {
            label: i18n::text(section.name_key(), cx),
            sign: Some(section.sign()),
            keys: keys_of(section),
            // How many profiles are open now.
            count: working.clone().filter(|_| section == Section::Profiles),
            ..Place::default()
        }))
        .current(Section::ALL.iter().position(|&section| section == current));
        let (icon, other_theme) = match theme::mode(cx) {
            ThemeMode::Light => (Icon::Moon, "section.dark"),
            ThemeMode::Dark => (Icon::Sun, "section.light"),
        };
        let other_theme = i18n::text(other_theme, cx);
        let has_traffic_lights = cfg!(target_os = "macos") && !window.is_fullscreen();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(metrics::MENU)
            .p(px(12.))
            .rounded(metrics::RADIUS_ISLAND)
            .bg(t.bg.island)
            .children(has_traffic_lights.then(|| drags_window(div()).h(metrics::TRAFFIC_LIGHTS)))
            .child(
                drags_window(menu_line(Mark::new(px(30.))))
                    .pt(px(6.))
                    .pb(px(20.))
                    .child(div().text_role(TextRole::Heading).child("HiddenPool")),
            )
            .child(sections)
            .child(drags_window(div()).flex_1())
            .child(LineButton::new(
                "switch-theme",
                icon,
                other_theme,
                |_, cx| switch_theme(cx),
            ))
    }

    /// The strip the window is dragged by.
    #[cfg(target_os = "macos")]
    fn caption(_: &App) -> impl IntoElement {
        drags_window(div()).flex_none().h(metrics::GAP)
    }

    /// The strip the window is dragged by, and its three buttons.
    #[cfg(not(target_os = "macos"))]
    fn caption(cx: &App) -> impl IntoElement {
        let buttons = WindowButtons::new(CaptionNames {
            minimize: i18n::text("window.minimize", cx),
            maximize: i18n::text("window.maximize", cx),
            restore: i18n::text("window.restore", cx),
            close: i18n::text("window.close", cx),
        });
        div()
            .flex()
            .flex_none()
            .h(metrics::CAPTION)
            .child(drags_window(div()).flex_1())
            // Whatever is open over the page, the window can be moved away and closed.
            .child(deferred(buttons).with_priority(WINDOW_LAYER))
    }

    fn page(&self, cx: &App) -> AnyElement {
        match *Ui::global(cx).section.read(cx) {
            Section::Settings => self.settings.clone().into_any_element(),
            Section::Profiles => self.profiles.clone().into_any_element(),
            Section::Engines => self.engines.clone().into_any_element(),
            Section::Routes => self.proxies.clone().into_any_element(),
            Section::Extensions => self.extensions.clone().into_any_element(),
            Section::Agents => self.agents.clone().into_any_element(),
        }
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let section = *Ui::global(cx).section.read(cx);
        let page = div()
            .track_focus(&self.page)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(self.page(cx));
        // Every page comes in anew.
        let page = motion::arrive(page, section.name_key(), window, cx);
        div()
            .size_full()
            .flex()
            .gap(metrics::GAP)
            .p(metrics::GAP)
            .bg(t.bg.ground)
            .text_role(TextRole::Body)
            .text_color(t.text.primary)
            .on_action(|_: &OpenProfiles, _, cx| section::open(Section::Profiles, cx))
            .on_action(|_: &OpenRoutes, _, cx| section::open(Section::Routes, cx))
            .on_action(|_: &OpenExtensions, _, cx| section::open(Section::Extensions, cx))
            .on_action(|_: &OpenEngines, _, cx| section::open(Section::Engines, cx))
            .on_action(|_: &OpenAgents, _, cx| section::open(Section::Agents, cx))
            .on_action(|_: &OpenSettings, _, cx| section::open(Section::Settings, cx))
            .on_action(|_: &OpenPalette, window, cx| palette::show(window, cx))
            .on_action(|_: &ShowShortcuts, window, cx| shortcuts::show(window, cx))
            .on_action(|_: &SwitchTheme, _, cx| switch_theme(cx))
            .on_action(|_: &CopyReport, window, cx| copy_report(window, cx))
            .on_action(|_: &Quit, _, cx| super::quit(cx))
            .on_action(|_: &LockProfiles, _, cx| password::lock_all(cx))
            .on_action(|_: &OpenFile, window, cx| transfer::choose_file(window, cx))
            .on_action(|_: &StopAgents, _, cx| super::agents::stop_all(cx))
            .on_action(cx.listener(|this, _: &NextRegion, window, cx| {
                this.next_region(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.focus_search(window, cx);
            }))
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                this.take_files(files.paths(), window, cx);
            }))
            .child(self.menu(window, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(metrics::GAP)
                    // The strip begins at the very edge of the window.
                    .mt(-metrics::GAP)
                    .child(Self::caption(cx))
                    .children(banners(cx))
                    .children(asks::bars(cx))
                    .children(transfer::bar(cx))
                    .children(updates::bar(cx))
                    .child(page),
            )
            .child(ToastAnnouncer)
    }
}

/// The name of the window for the taskbar and for screen readers.
fn name_window(window: &mut Window, cx: &App) {
    let section = *Ui::global(cx).section.read(cx);
    let name = i18n::text(section.name_key(), cx);
    window.set_window_title(&i18n::text_with("window.title", "section", &name, cx));
}

/// Problems from the start that stay on screen until the person has read them.
fn banners(cx: &App) -> Vec<Banner> {
    type Forget = fn(&mut super::StartupNotes);
    let notes = Ui::global(cx).notes.read(cx);
    let damaged = notes.damaged_settings.as_ref().map(|backup| {
        let path = backup.display().to_string();
        i18n::text_with("notice.settings_damaged", "path", &path, cx)
    });
    let text = |is_so: bool, key| is_so.then(|| i18n::text(key, cx));
    let out_of_reach = text(notes.settings_out_of_reach, "notice.settings_out_of_reach");
    let banners: [(_, _, Forget); 4] = [
        ("settings-damaged", damaged, |notes| {
            notes.damaged_settings = None;
        }),
        ("settings-out-of-reach", out_of_reach, |notes| {
            notes.settings_out_of_reach = false;
        }),
        (
            "copy-stayed",
            text(notes.copy_stayed, "notice.copy_stayed"),
            |notes| notes.copy_stayed = false,
        ),
        (
            "log-failed",
            text(notes.log_failed, "notice.log_failed"),
            |notes| notes.log_failed = false,
        ),
    ];
    let banner = |(id, text, forget): (&'static str, Option<SharedString>, Forget)| {
        Some(Banner::new(id, text?).child(understood(id, cx, forget)))
    };
    banners.into_iter().filter_map(banner).collect()
}

/// The button of the banner with this id.
fn understood(
    id: &'static str,
    cx: &App,
    forget: fn(&mut super::StartupNotes),
) -> impl IntoElement + use<> {
    Action::new(
        (id, 0_usize),
        i18n::text("notice.ok", cx),
        ActionLook::Raised,
        move |_, cx| {
            Ui::global(cx).notes.clone().update(cx, |notes, cx| {
                forget(notes);
                cx.notify();
            });
        },
    )
    .small()
}

/// Says once that the program crashed last time.
fn tell_about_crash(window: &mut Window, cx: &mut App) {
    let notes = Ui::global(cx).notes.clone();
    let crashed = notes.update(cx, |notes, _| std::mem::take(&mut notes.crashed_last_time));
    if crashed {
        let copy = (
            i18n::text("settings.report.copy", cx),
            std::rc::Rc::new(copy_report) as hp_ui::components::Callback,
        );
        let text = i18n::text("notice.crashed", cx);
        toast::show(ToastKind::Error, text, Some(copy), window, cx);
        sounds::play(Sound::Failed, cx);
    }
}

/// To the other theme than the one on screen, whatever Windows says.
fn switch_theme(cx: &mut App) {
    let next = match theme::mode(cx) {
        ThemeMode::Light => Theme::Dark,
        ThemeMode::Dark => Theme::Light,
    };
    let settings = Ui::global(cx).settings.clone();
    settings.update(cx, |settings, cx| settings.set_theme(next, cx));
}

/// Puts the text for a bug report on the clipboard.
pub fn copy_report(_: &mut Window, cx: &mut App) {
    send(SystemReport {}, cx, |report, window, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(report.text));
        let text = i18n::text("settings.report.copied", cx);
        toast::show(ToastKind::Info, text, None, window, cx);
    });
}
