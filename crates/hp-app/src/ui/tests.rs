//! The interface on a test platform without a screen, driven by keys, with a core made of a
//! few lines.
#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    KeyUpEvent, Keystroke, Modifiers, TestAppContext, VisualTestContext, Window, px, size,
};
use hp_core::{AppEnv, ShutdownSignal};
use hp_domain::command::app::AutostartView;
use hp_domain::command::settings::GeneralSettingsView;
use hp_domain::command::system::{StorageUsageOutput, SystemReportOutput};
use hp_domain::command::{BusFuture, Command, CommandBus, Envelope, OperationOutcome, Reply};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::event::CoreEvent;
use hp_domain::id::OperationId;
use hp_domain::settings::{FileSettings, Language, Settings, Theme};
use hp_platform::paths::{AppMode, DataRoots};
use hp_platform::sync::lock;
use hp_ui::ThemeMode;
use hp_ui::theme;
use serde_json::json;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use tokio::sync::{Semaphore, broadcast, mpsc};

use super::actions::CopyReport;
use super::section::{Section, open};
use super::settings_screen::{Part, show_part};
use super::settings_store::{Setting, SettingsStore};
use super::shell::Shell;
use super::{Start, StartupNotes, Ui, launch, window};

/// So much has been written into the journal of agents.
const ENTRIES: i64 = 250;

struct FakeCore {
    view: Mutex<GeneralSettingsView>,
    /// The names of the commands that came.
    asked: Mutex<Vec<&'static str>>,
    /// Refuses to change anything and to shut down.
    refuses: AtomicBool,
    /// Without a permit the folders are being measured for ever.
    disk: Semaphore,
    events: broadcast::Sender<CoreEvent>,
}

impl FakeCore {
    fn answer(&self, command: &Command) -> Result<serde_json::Value, CommandError> {
        let changes = matches!(
            command,
            Command::SettingsGeneralSet(_) | Command::AppQuit(_)
        );
        if self.refuses.load(Ordering::Relaxed) && changes {
            return Err(CommandError::new(ErrorCode::StorageError, []));
        }
        let value = match command {
            Command::SettingsGeneralGet(_) => serde_json::to_value(&*lock(&self.view)),
            Command::SettingsGeneralSet(change) => {
                let mut view = lock(&self.view);
                let patch = change.file.clone().unwrap_or_else(|| json!({}));
                view.file = view.file.patched(&patch).unwrap().0;
                view.revision += 1;
                serde_json::to_value(&*view)
            }
            Command::AppAutostartGet(_) | Command::AppAutostartSet(_) => {
                serde_json::to_value(AutostartView {
                    available: true,
                    enabled: false,
                })
            }
            Command::StorageUsage(_) => serde_json::to_value(StorageUsageOutput {
                folders: Vec::new(),
            }),
            Command::SystemReport(_) => serde_json::to_value(SystemReportOutput {
                text: "the report".to_owned(),
            }),
            Command::AgentJournal(asked) => {
                let last = asked.before.map_or(ENTRIES, |before| before - 1);
                let ids = (1..=last).rev().take(asked.limit as usize);
                let entry = |id| {
                    json!({ "id": id, "at": 0, "agent": "Cursor", "command": "page_click",
                        "profile_ids": [], "params": "{}", "took_ms": 5 })
                };
                Ok(ids.map(entry).collect())
            }
            _ => Ok(json!({})),
        };
        Ok(value.unwrap())
    }
}

impl CommandBus for FakeCore {
    fn dispatch(&self, envelope: Envelope) -> BusFuture<'_, Reply> {
        lock(&self.asked).push(envelope.command.name().as_str());
        let answer = self.answer(&envelope.command).map(Reply::Done);
        let is_walk = matches!(envelope.command, Command::StorageUsage(_));
        Box::pin(async move {
            if is_walk {
                let _walked = self.disk.acquire().await;
            }
            answer
        })
    }

    fn wait(&self, _: OperationId, _: Duration) -> BusFuture<'_, OperationOutcome> {
        Box::pin(std::future::pending())
    }

    fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.events.subscribe()
    }
}

/// A started interface.
struct Stage {
    /// Runs only inside [`Self::settle`], so nothing happens behind the back of a test.
    core_runtime: Runtime,
    core: Arc<FakeCore>,
    shutdown: ShutdownSignal,
    window: VisualTestContext,
    data: TempDir,
}

impl Stage {
    fn new(cx: &mut TestAppContext) -> Self {
        Self::with(false, cx)
    }

    fn with(refuses: bool, cx: &mut TestAppContext) -> Self {
        let core_runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut file = FileSettings::default();
        file.ui.language = Language::Ru;
        file.ui.theme = Theme::Light;
        let view = GeneralSettingsView {
            file,
            db: Settings::default(),
            revision: 1,
            corrections: Vec::new(),
        };
        let core = Arc::new(FakeCore {
            view: Mutex::new(view.clone()),
            asked: Mutex::new(Vec::new()),
            refuses: AtomicBool::new(refuses),
            disk: Semaphore::new(1),
            events: broadcast::channel(16).0,
        });
        let data = tempfile::tempdir().unwrap();
        let roots = data.path().to_path_buf();
        let env = AppEnv {
            exe: "hiddenpool.exe".into(),
            roots: DataRoots::new(roots, AppMode::Installed),
            version: "1.2.3",
            commit: "",
            built_at: None,
        };
        let shutdown = ShutdownSignal::default();
        let start = Start {
            runtime: core_runtime.handle().clone(),
            core: Arc::clone(&core) as Arc<dyn CommandBus>,
            shutdown: shutdown.clone(),
            activations: mpsc::unbounded_channel().1,
            settings: view,
            env,
            notes: StartupNotes::default(),
            background: false,
            headless: true,
        };
        cx.update(|cx| launch(start, std::rc::Rc::default(), cx));
        cx.run_until_parked();
        let window = VisualTestContext::from_window(cx.windows()[0], cx);
        let mut stage = Self {
            core_runtime,
            core,
            shutdown,
            window,
            data,
        };
        stage.settle();
        stage
    }

    /// Lets the core work for `time`.
    fn wait(&self, time: Duration) {
        // The timer has to be made inside the runtime.
        self.core_runtime
            .block_on(async { tokio::time::sleep(time).await });
    }

    /// Lets the core and the interface answer each other until both are quiet.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.wait(Duration::from_millis(1));
            self.window.run_until_parked();
        }
    }

    fn press(&mut self, keys: &str) {
        self.window.simulate_keystrokes(keys);
        self.settle();
    }

    fn title(&mut self) -> String {
        self.window.window_title().unwrap_or_default()
    }

    fn has_dialog(&mut self) -> bool {
        self.window.update(Window::has_active_dialog)
    }

    fn count(&self, command: &str) -> usize {
        let asked = self.core.asked.lock().unwrap();
        asked.iter().filter(|name| **name == command).count()
    }

    fn change(
        &mut self,
        act: impl FnOnce(&mut SettingsStore, &mut gpui_kit::Context<SettingsStore>),
    ) {
        self.window
            .update(|_, cx| Ui::global(cx).settings.clone().update(cx, act));
        self.settle();
    }
}

#[gpui_kit::test]
fn keys_open_sections_and_the_window_names_the_open_one(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    assert_eq!(stage.title(), "HiddenPool: Профили");
    for (keys, title) in [
        ("secondary-2", "HiddenPool: Прокси"),
        ("secondary-5", "HiddenPool: Агенты"),
        ("secondary-,", "HiddenPool: Настройки"),
        ("secondary-1", "HiddenPool: Профили"),
    ] {
        stage.press(keys);
        assert_eq!(stage.title(), title, "{keys}");
    }
}

#[gpui_kit::test]
fn keys_work_on_after_the_focused_field_went_away(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    // The search field of the settings has the focus and disappears with its section.
    for keys in ["secondary-,", "secondary-f", "secondary-1", "secondary-2"] {
        stage.press(keys);
    }
    assert_eq!(stage.title(), "HiddenPool: Прокси");
}

#[gpui_kit::test]
fn a_new_theme_and_language_apply_at_once(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    stage.change(|settings, cx| settings.set_theme(Theme::Dark, cx));
    let mode = stage.window.update(|_, cx| theme::mode(cx));
    assert_eq!(mode, ThemeMode::Dark);
    stage.change(|settings, cx| settings.set_language(Language::En, cx));
    stage.press("secondary-,");
    assert_eq!(stage.title(), "HiddenPool: Settings");
}

#[gpui_kit::test]
fn a_refused_change_keeps_the_old_value_and_is_explained(cx: &mut TestAppContext) {
    let mut stage = Stage::with(true, cx);
    stage.change(|settings, cx| settings.set_theme(Theme::Dark, cx));
    stage.window.update(|_, cx| {
        assert_eq!(theme::mode(cx), ThemeMode::Light);
        assert_eq!(SettingsStore::read(cx).ui.theme, Theme::Light);
        let settings = Ui::global(cx).settings.read(cx);
        let refusal = settings.refusal(Setting::Theme).unwrap();
        assert_eq!(
            window::explain(refusal, cx),
            "Ошибка чтения или записи данных."
        );
        assert!(settings.refusal(Setting::Language).is_none());
    });
}

#[gpui_kit::test]
fn a_refusal_stays_until_the_same_setting_is_changed(cx: &mut TestAppContext) {
    let mut stage = Stage::with(true, cx);
    stage.change(|settings, cx| settings.set_theme(Theme::Dark, cx));
    stage.change(|settings, cx| settings.set_sounds(false, cx));
    let refused = |stage: &mut Stage| {
        stage.window.update(|_, cx| {
            let settings = Ui::global(cx).settings.read(cx);
            [Setting::Theme, Setting::Sounds].map(|setting| settings.refusal(setting).is_some())
        })
    };
    assert_eq!(refused(&mut stage), [true, true]);
    // The place of the window is kept without the person asking.
    stage.core.refuses.store(false, Ordering::Relaxed);
    stage.change(|settings, cx| settings.remember_windows(&[], cx));
    assert_eq!(refused(&mut stage), [true, true]);
    stage.change(|settings, cx| settings.set_theme(Theme::Dark, cx));
    assert_eq!(refused(&mut stage), [false, true]);
}

#[gpui_kit::test]
fn the_palette_understands_the_wrong_keyboard_layout(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    stage.press("secondary-k");
    assert!(stage.has_dialog());
    // «Прокси» typed with the English layout on.
    stage.window.simulate_input("ghjrcb");
    stage.settle();
    stage.press("enter");
    assert_eq!(stage.title(), "HiddenPool: Прокси");
    assert!(!stage.has_dialog());
}

#[gpui_kit::test]
fn escape_closes_the_list_of_shortcuts(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    stage.press("secondary-/");
    assert!(stage.has_dialog());
    stage.press("escape");
    assert!(!stage.has_dialog());
}

#[gpui_kit::test]
fn the_report_goes_to_the_clipboard(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    stage.window.dispatch_action(CopyReport);
    stage.settle();
    let copied = stage
        .window
        .read_from_clipboard()
        .and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("the report"));
}

#[gpui_kit::test]
fn closing_without_a_tray_icon_shuts_the_core_down_first(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    assert!(
        !stage.window.simulate_close(),
        "the window went before the core"
    );
    stage.settle();
    assert_eq!(stage.count("app_quit"), 1);
}

#[gpui_kit::test]
fn changes_from_outside_reach_the_screen(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    {
        let mut view = stage.core.view.lock().unwrap();
        view.file.ui.theme = Theme::Dark;
        view.revision = 9;
    }
    stage
        .core
        .events
        .send(CoreEvent::SettingsChanged { revision: 9 })
        .unwrap();
    // Events are collected for a moment before they are told.
    stage.wait(Duration::from_millis(120));
    stage.settle();
    let mode = stage.window.update(|_, cx| theme::mode(cx));
    assert_eq!(mode, ThemeMode::Dark);
}

#[gpui_kit::test]
fn the_program_ends_even_if_the_core_refuses_to_shut_down(cx: &mut TestAppContext) {
    let mut stage = Stage::with(true, cx);
    stage.press("secondary-q");
    assert!(stage.shutdown.is_triggered());
}

#[gpui_kit::test]
fn f6_leads_to_the_menu_and_arrows_walk_it(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    stage.press("f6");
    stage.press("down");
    stage.press("enter");
    // A section opens when the key comes up again, like a button of Windows.
    stage.window.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
    });
    assert_eq!(stage.title(), "HiddenPool: Прокси");
}

/// An agent at work has the journal read again and again.
#[gpui_kit::test]
fn the_earlier_entries_come_while_the_journal_is_read_again(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let journal = stage.window.update(|window, cx| {
        let shell = Root::read(window, cx).view().clone();
        let shell = shell.downcast::<Shell>().unwrap();
        shell.read(cx).agents().read(cx).journal().clone()
    });
    let mut read = |older: bool| {
        stage.window.update(|_, cx| {
            journal.update(cx, |journal, cx| {
                journal.refresh(cx);
                if older {
                    journal.read_older(cx);
                }
            });
        });
        stage.settle();
        let entries = stage
            .window
            .update(|_, cx| journal.read(cx).entries.clone());
        entries.iter().map(|entry| entry.id).collect::<Vec<_>>()
    };
    assert_eq!(read(false).len(), 100);
    let expected: Vec<i64> = (51..=ENTRIES).rev().collect();
    assert_eq!(read(true), expected);
}

#[gpui_kit::test]
fn opening_a_part_of_the_settings_asks_the_core_anew(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    stage.window.update(|_, cx| show_part(Part::Storage, cx));
    stage.settle();
    let asked = stage.count("storage_usage");
    assert_eq!(asked, 0, "the settings are not on screen");
    stage.press("secondary-,");
    assert_eq!(stage.count("storage_usage"), 1);
}

#[gpui_kit::test]
fn the_folders_are_there_before_they_are_measured(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    stage.core.disk.forget_permits(1);
    stage.window.update(|_, cx| show_part(Part::Storage, cx));
    stage.press("secondary-,");
    let folder = format!("open-{}", stage.data.path().display());
    assert!(stage.window.debug_bounds(folder.leak()).is_some());
    // Whoever comes back waits for the same answer.
    stage.press("secondary-1");
    stage.press("secondary-,");
    assert_eq!(stage.count("storage_usage"), 1);
    stage.core.disk.add_permits(1);
    stage.settle();
    stage.press("secondary-1");
    stage.press("secondary-,");
    assert_eq!(stage.count("storage_usage"), 2);
}

/// This core knows nothing of browsers and updates, so its answers cannot be read.
#[gpui_kit::test]
fn what_could_not_be_read_is_told_and_asked_for_again(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    stage.window.update(|_, cx| show_part(Part::About, cx));
    let mut asks_again = |section, command, button: &'static str| {
        stage.window.update(|_, cx| open(section, cx));
        stage.settle();
        let before = stage.count(command);
        let place = stage.window.debug_bounds(button).unwrap().center();
        stage.window.simulate_click(place, Modifiers::default());
        stage.settle();
        assert_eq!(stage.count(command), before + 1, "{command}");
    };
    asks_again(Section::Engines, "engine_list", "empty-action");
    asks_again(Section::Settings, "update_status", "updates-again");
}

#[gpui_kit::test]
fn what_went_wrong_at_the_start_stays_until_it_has_been_read(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let notes = stage.window.update(|_, cx| Ui::global(cx).notes.clone());
    let everything = StartupNotes {
        damaged_settings: Some("settings.toml.damaged".into()),
        settings_out_of_reach: true,
        copy_stayed: true,
        log_failed: true,
        crashed_last_time: false,
    };
    stage.window.update(|_, cx| {
        notes.update(cx, |notes, cx| {
            *notes = everything;
            cx.notify();
        });
    });
    for button in [
        "copy-stayed-0",
        "log-failed-0",
        "settings-damaged-0",
        "settings-out-of-reach-0",
    ] {
        stage.settle();
        let place = stage.window.debug_bounds(button).unwrap().center();
        stage.window.simulate_click(place, Modifiers::default());
    }
    stage.settle();
    let left = stage.window.update(|_, cx| notes.read(cx).clone());
    let is_told = left.settings_out_of_reach || left.copy_stayed || left.log_failed;
    assert!(!is_told && left.damaged_settings.is_none(), "{left:?}");
}

#[gpui_kit::test]
fn the_place_of_the_window_is_saved_once_it_rests(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    for width in [1000., 1100., 1200.] {
        stage.window.simulate_resize(size(px(width), px(700.)));
        // The edge is still being dragged.
        stage
            .window
            .executor()
            .advance_clock(Duration::from_millis(100));
        stage.settle();
    }
    stage
        .window
        .executor()
        .advance_clock(Duration::from_secs(1));
    stage.settle();
    let view = stage.core.view.lock().unwrap();
    let widths: Vec<_> = view
        .file
        .ui
        .windows
        .iter()
        .map(|place| place.width)
        .collect();
    assert_eq!(widths, [1200]);
    assert_eq!(view.revision, 2, "every step of the way was saved");
}
