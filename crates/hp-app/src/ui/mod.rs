//! The interface (07 §22): one GPUI application on the main thread. It shows the state of the
//! core and sends it commands; it never touches files or the database itself.

mod actions;
mod agents;
pub(crate) mod app_icon;
mod appearance;
mod awaited;
mod card;
mod choose;
mod close_question;
mod confirm;
mod cookies;
mod copies;
mod core_link;
mod engines;
mod exchange;
mod extensions;
mod files;
mod format;
mod i18n;
mod in_memory;
mod list_page;
#[cfg(target_os = "macos")]
mod mac;
mod page_head;
mod palette;
mod password_fields;
mod placement;
mod profiles;
mod proxies;
#[cfg(target_os = "macos")]
mod removal;
mod section;
mod selection;
mod settings_controls;
mod settings_screen;
mod settings_store;
#[cfg(windows)]
pub(crate) mod setup;
mod shell;
#[cfg(all(test, feature = "test-support"))]
mod shell_tests;
mod shortcuts;
mod sounds;
#[cfg(feature = "test-support")]
pub(crate) mod stage;
#[cfg(all(test, feature = "test-support"))]
mod testing;
#[cfg(all(test, feature = "test-support"))]
mod tests;
mod tick;
mod transfer;
mod tray;
mod updates;
mod window;
mod written;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Entity, Global, QuitMode, Window};
use hp_core::{AppEnv, ShutdownSignal};
use hp_domain::command::settings::GeneralSettingsView;
use hp_domain::command::{Caller, CommandBus};
use hp_domain::session::SessionState;
use hp_platform::paths::AppMode;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

use crate::connect::Places;
use crate::ui::agents::AgentsStore;
use crate::ui::confirm::Question;
use crate::ui::core_link::CoreLink;
use crate::ui::engines::EnginesStore;
use crate::ui::extensions::ExtensionsStore;
use crate::ui::in_memory::MemoryStore;
use crate::ui::profiles::ProfilesStore;
use crate::ui::proxies::ProxiesStore;
use crate::ui::section::Section;
use crate::ui::settings_screen::Part;
use crate::ui::settings_store::SettingsStore;
use crate::ui::transfer::TransferStore;
use crate::ui::updates::UpdatesStore;
use crate::ui::written::Ending;

/// What went wrong before there was a window to say it in.
#[allow(
    clippy::struct_excessive_bools,
    reason = "troubles that have nothing to do with each other"
)]
#[derive(Debug, Clone, Default)]
pub struct StartupNotes {
    /// Where a `settings.toml` that makes no sense was moved to.
    pub damaged_settings: Option<PathBuf>,
    /// Something has held `settings.toml`.
    pub settings_out_of_reach: bool,
    /// The person has chosen a backup, and it could not be put back.
    pub copy_stayed: bool,
    pub log_failed: bool,
    pub crashed_last_time: bool,
}

/// Everything the interface needs from the start of the program.
pub struct Start {
    pub runtime: Handle,
    pub core: Arc<dyn CommandBus>,
    pub shutdown: ShutdownSignal,
    /// One message for every further start of the program.
    pub activations: mpsc::UnboundedReceiver<()>,
    pub settings: GeneralSettingsView,
    pub env: AppEnv,
    pub notes: StartupNotes,
    /// Start next to the clock, without a window.
    pub background: bool,
    /// For tests and scripts: nothing appears on the screen, neither window nor tray icon.
    pub headless: bool,
}

impl std::fmt::Debug for Start {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Start").finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UiError {
    #[error("the window did not open: {0}")]
    Window(String),
}

/// What every part of the interface may use.
struct Ui {
    core: CoreLink,
    settings: Entity<SettingsStore>,
    profiles: Entity<ProfilesStore>,
    engines: Entity<EnginesStore>,
    memory: Entity<MemoryStore>,
    proxies: Entity<ProxiesStore>,
    extensions: Entity<ExtensionsStore>,
    agents: Entity<AgentsStore>,
    transfer: Entity<TransferStore>,
    updates: Entity<UpdatesStore>,
    /// A search another page wants the page of the profiles to do.
    wanted_profiles: Entity<Option<String>>,
    /// The section on screen. It outlives the window, which is closed while the program works
    /// next to the clock.
    section: Entity<Section>,
    /// The part of the settings on screen, for the same reason.
    settings_part: Entity<Part>,
    env: AppEnv,
    /// Where programs with agents keep their settings.
    places: Places,
    notes: Entity<StartupNotes>,
    ending: Entity<Ending>,
    headless: bool,
}

impl Global for Ui {}

impl Ui {
    fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}

/// Runs the interface until the core has shut down. Call on the main thread.
pub fn run(start: Start) -> Result<(), UiError> {
    run_and(start, |_| {})
}

/// [`run`] that calls `then` once everything has started.
pub(crate) fn run_and(start: Start, then: impl FnOnce(&mut App) + 'static) -> Result<(), UiError> {
    let failure = Rc::new(Cell::new(None));
    let report = Rc::clone(&failure);
    let app = gpui_kit::application().with_assets(hp_ui::Icons);
    #[cfg(target_os = "macos")]
    let app = mac::prepare(app, !start.headless && !start.background);
    app.run(move |cx| {
        launch(start, report, cx);
        end_with_the_system(cx);
        #[cfg(target_os = "macos")]
        mac::follow_the_system(cx);
        then(cx);
    });
    match failure.take() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Where the start leaves the error that ended it.
type Failure = Rc<Cell<Option<UiError>>>;

fn launch(start: Start, failure: Failure, cx: &mut App) {
    // The program outlives its window: it goes on next to the clock.
    cx.set_quit_mode(QuitMode::Explicit);
    // Windows writes the name down for notifications, and a portable program tells it nothing.
    // A Mac takes the name from the program itself.
    if !start.headless && start.env.roots.mode != AppMode::Portable {
        cx.set_app_identity("HiddenPool", "HiddenPool");
    }
    let core = CoreLink::new(start.runtime, start.core, start.shutdown);
    let settings = cx.new(|_| SettingsStore::new(core.clone(), start.settings));
    let profiles = cx.new(|cx| ProfilesStore::new(core.clone(), cx));
    let engines = cx.new(|cx| EnginesStore::new(core.clone(), cx));
    let memory = cx.new(|_| MemoryStore::default());
    let proxies = cx.new(|cx| ProxiesStore::new(core.clone(), cx));
    let extensions = cx.new(|cx| ExtensionsStore::new(core.clone(), cx));
    let agents = cx.new(|cx| AgentsStore::new(core.clone(), cx));
    let updates = cx.new(|cx| UpdatesStore::new(core.clone(), cx));
    let transfer = transfer::new_store(cx);
    // Without a window it is a test, and nobody's programs are its business.
    let nowhere = || Places::inside(&start.env.roots.data.join("home"));
    let real = Some(()).filter(|()| !start.headless);
    let places = real.and_then(|()| Places::of_this_person());
    let places = places.unwrap_or_else(nowhere);
    let ending = cx.new(|_| Ending::new(&core));
    let ui = Ui {
        core,
        settings,
        profiles,
        engines,
        memory,
        proxies,
        extensions,
        agents,
        transfer,
        updates,
        wanted_profiles: cx.new(|_| None),
        section: cx.new(|_| Section::Profiles),
        settings_part: cx.new(|_| Part::Look),
        env: start.env,
        places,
        notes: cx.new(|_| start.notes),
        ending,
        headless: start.headless,
    };
    cx.set_global(ui);
    in_memory::look_again(cx, |_| {});
    agents::lead_again(cx);
    appearance::init(cx);
    actions::init(cx);
    #[cfg(target_os = "macos")]
    mac::init(cx);
    core_link::watch(cx);
    quit_with_the_core(cx);
    show_on_activation(start.activations, cx);
    profiles::broken::init(cx);
    if !start.headless {
        tray::init(cx);
        // A press on "an agent asks" brings the window with its question.
        cx.on_system_notification_response(|_, cx| window::show(cx));
    }
    if !start.background {
        window::open_first(failure, cx);
    }
}

/// What the person is asked about before the end: the work with a file and open browsers end together
/// with the program, and data that are not encrypted lie there without it. `None`: nothing of that.
fn ends_with_the_program(cx: &App) -> Option<Question> {
    let lists = Ui::global(cx).profiles.read(cx).lists();
    let stays_open = SettingsStore::read(cx).app.keep_browsers_on_exit;
    // Its data are on their way into a file, so it is not open.
    let is_moving = |state: &SessionState| matches!(state, SessionState::Moving { .. });
    let is_open = |state: &&SessionState| state.is_active() && !stays_open && !is_moving(state);
    let open = lists.sessions.values().filter(is_open).count();
    let browsers = (open > 0).then(|| {
        let text = if lists.is_disposable_open() {
            "closing.open_text_disposable"
        } else {
            "closing.open_text"
        };
        let title = i18n::text_counted("closing.open", open, cx);
        (title, i18n::text(text, cx))
    });
    // Of what an agent does with a file only the profiles tell.
    let of_agent = || lists.sessions.values().any(is_moving).then_some("export");
    let file = transfer::at_work(cx).or_else(of_agent).map(|kind| {
        let text = |part| i18n::text(&format!("closing.{kind}.{part}"), cx);
        (text("title"), text("text"))
    });
    let unsealed = lists.unsealed_count();
    let data = (unsealed > 0).then(|| {
        let text = i18n::text_counted("closing.unsealed", unsealed, cx);
        (i18n::text("closing.really", cx), text)
    });
    let asked = file.into_iter().chain(browsers).chain(data);
    let (titles, texts): (Vec<_>, Vec<_>) = asked.unzip();
    Some(Question {
        title: titles.into_iter().next()?,
        text: texts.join(" ").into(),
        yes: i18n::text("closing.quit", cx),
    })
}

/// Asks the core to shut down; the interface follows it. Asks the person first about what ends with
/// the program.
pub(crate) fn quit(cx: &mut App) {
    let ui = Ui::global(cx);
    let question = ends_with_the_program(cx).filter(|_| !ui.headless);
    let Some(question) = question else {
        ui.core.quit(Caller::Ui);
        return;
    };
    let Some(place) = confirm::once("quit", cx) else {
        return;
    };
    window::show_and(cx, |window, cx| {
        let quit = move |_: &mut Window, cx: &mut App| {
            let _held = &place;
            Ui::global(cx).core.quit(Caller::Ui);
        };
        confirm::ask(question, quit, window, cx);
    });
}

/// Saves what is still being typed.
fn save_the_rest(cx: &mut App) {
    let ending = Ui::global(cx).ending.clone();
    ending.update(cx, Ending::tell);
}

/// Windows shuts down or the person signs out: GPUI hears of it, and the program is gone as soon as
/// it has told everybody.
fn end_with_the_system(cx: &App) {
    let ends = cx.on_app_quit(|cx| {
        if !Ui::global(cx).core.has_stopped() {
            #[cfg(windows)]
            hp_platform::desktop::explain_shutdown(&i18n::text("closing.system_waits", cx));
            save_the_rest(cx);
            Ui::global(cx).core.quit_now();
        }
        std::future::ready(())
    });
    ends.detach();
}

fn quit_with_the_core(cx: &mut App) {
    let core = &Ui::global(cx).core;
    let (ends, stopped) = (core.ends(), core.stopped());
    cx.spawn(async move |cx| {
        ends.await;
        cx.update(save_the_rest);
        stopped.await;
        cx.update(|cx| agents::take_the_notice_back(cx)).await;
        cx.update(|cx| {
            tray::remove(cx);
            end(cx);
        });
    })
    .detach();
}

#[cfg(windows)]
fn end(cx: &mut App) {
    cx.quit();
}

/// The way of GPUI ends the process at once, and there is work after the interface: the core
/// saves the rest, and a newer version takes the place of this one.
#[cfg(target_os = "macos")]
fn end(cx: &mut App) {
    cx.shutdown();
    hp_platform::event_loop::end();
}

fn show_on_activation(mut activations: mpsc::UnboundedReceiver<()>, cx: &mut App) {
    cx.spawn(async move |cx| {
        while activations.recv().await.is_some() {
            cx.update(window::show);
        }
    })
    .detach();
}
