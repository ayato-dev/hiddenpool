//! The interface on a test platform without a screen, driven by keys, with a core made of a
//! few lines.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext};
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
use hp_ui::ThemeMode;
use hp_ui::theme;
use serde_json::json;
use tokio::runtime::Runtime;
use tokio::sync::{broadcast, mpsc};

use super::actions::CopyReport;
use super::settings_store::{Setting, SettingsStore};
use super::{Start, StartupNotes, Ui, launch, window};

struct FakeCore {
    view: Mutex<GeneralSettingsView>,
    /// The names of the commands that came.
    asked: Mutex<Vec<&'static str>>,
    refuses_changes: bool,
    events: broadcast::Sender<CoreEvent>,
}

impl FakeCore {
    fn answer(&self, command: &Command) -> Result<serde_json::Value, CommandError> {
        let lock = || self.view.lock().unwrap_or_else(PoisonError::into_inner);
        let value = match command {
            Command::SettingsGeneralGet(_) => serde_json::to_value(&*lock()),
            Command::SettingsGeneralSet(change) => {
                if self.refuses_changes {
                    return Err(CommandError::new(ErrorCode::StorageError, []));
                }
                let mut view = lock();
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
            _ => Ok(json!({})),
        };
        Ok(value.unwrap())
    }
}

impl CommandBus for FakeCore {
    fn dispatch(&self, envelope: Envelope) -> BusFuture<'_, Reply> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(envelope.command.name().as_str());
        let answer = self.answer(&envelope.command).map(Reply::Done);
        Box::pin(std::future::ready(answer))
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
    window: VisualTestContext,
}

impl Stage {
    fn new(cx: &mut TestAppContext) -> Self {
        Self::with(false, cx)
    }

    fn with(refuses_changes: bool, cx: &mut TestAppContext) -> Self {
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
            refuses_changes,
            events: broadcast::channel(16).0,
        });
        let env = AppEnv {
            exe: "hiddenpool.exe".into(),
            roots: DataRoots::from("data".into(), AppMode::Installed, &FileSettings::default()),
            version: "1.2.3",
            commit: "",
            built_at: None,
        };
        let start = Start {
            runtime: core_runtime.handle().clone(),
            core: Arc::clone(&core) as Arc<dyn CommandBus>,
            shutdown: ShutdownSignal::default(),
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
            window,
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
        self.window
            .update(|window, cx| window.has_active_dialog(cx))
    }

    fn was_asked(&self, command: &str) -> bool {
        self.core.asked.lock().unwrap().contains(&command)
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
        ("ctrl-2", "HiddenPool: Прокси"),
        ("ctrl-5", "HiddenPool: Агенты"),
        ("ctrl-,", "HiddenPool: Настройки"),
        ("ctrl-1", "HiddenPool: Профили"),
    ] {
        stage.press(keys);
        assert_eq!(stage.title(), title, "{keys}");
    }
}

#[gpui_kit::test]
fn keys_work_on_after_the_focused_field_went_away(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    // The search field of the settings has the focus and disappears with its section.
    for keys in ["ctrl-,", "ctrl-f", "ctrl-1", "ctrl-2"] {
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
    stage.press("ctrl-,");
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
        assert_eq!(window::explain(refusal, cx), "Не получилось сохранить.");
        assert!(settings.refusal(Setting::Language).is_none());
    });
}

#[gpui_kit::test]
fn the_palette_understands_the_wrong_keyboard_layout(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    stage.press("ctrl-k");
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
    stage.press("ctrl-/");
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
    assert!(stage.was_asked("app_quit"));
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
