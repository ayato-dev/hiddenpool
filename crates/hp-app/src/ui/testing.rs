//! The whole interface on a platform without a screen, with a real core behind it.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    App, Bounds, Entity, ExternalPaths, FileDropEvent, KeyDownEvent, KeyUpEvent, Keystroke,
    Modifiers, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext, VisualTestContext,
    Window, point, px,
};
use hp_core::{
    AppEnv, Core, CoreDeps, ENGINES, EngineIndex, Packages, SettingsService, ShutdownSignal,
};
use hp_domain::command::profiles::ProfileCreate;
use hp_domain::command::routes::RouteCreate;
use hp_domain::command::{
    BusFuture, Caller, Command, CommandBus, Envelope, OperationOutcome, Reply, Request,
};
use hp_domain::event::CoreEvent;
use hp_domain::id::OperationId;
use hp_domain::identity::Computer;
use hp_domain::profile::{EngineId, ProfileCard};
use hp_domain::route::RouteCard;
use hp_domain::settings::{FileSettings, Language, Settings, Theme};
use hp_domain::{RouteId, SystemClock};
use hp_platform::paths::{AppMode, DataRoots};
use hp_platform::test_support::MemoryKeychain;
use hp_store::Store;
use serde_json::json;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use tokio::sync::{broadcast, mpsc};

use super::engines::EnginesStore;
use super::profiles::{Lists, ProfilesScreen};
use super::section::Section;
use super::shell::Shell;
use super::{Start, StartupNotes, Ui, launch};

/// The core, and how many of its answers somebody still waits for.
struct Counted {
    core: Core,
    awaited: Arc<AtomicUsize>,
}

impl CommandBus for Counted {
    fn dispatch(&self, envelope: Envelope) -> BusFuture<'_, Reply> {
        self.awaited.fetch_add(1, Ordering::Relaxed);
        let answered = Answered(Arc::clone(&self.awaited));
        Box::pin(async move {
            let _answered = answered;
            self.core.dispatch(envelope).await
        })
    }

    fn wait(&self, op: OperationId, timeout: Duration) -> BusFuture<'_, OperationOutcome> {
        self.core.wait(op, timeout)
    }

    fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.core.subscribe()
    }
}

/// Also when nobody waits for the answer any more.
struct Answered(Arc<AtomicUsize>);

impl Drop for Answered {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What a program that has ended has on the disk.
pub struct Left {
    pub profiles: Vec<ProfileCard>,
    pub routes: Vec<RouteCard>,
}

/// What a screen reader is given of a window: its things by their ids.
pub struct Told(serde_json::Value);

impl Told {
    fn nodes(&self) -> &serde_json::Map<String, serde_json::Value> {
        self.0["nodes"].as_object().unwrap()
    }

    /// The name of this thing, the words in it or what is told about it.
    fn words(&self, id: &str) -> Vec<String> {
        let node = &self.nodes()[id]["aria"];
        let words = ["label", "value", "description"].map(|key| node[key].as_str());
        words.into_iter().flatten().map(str::to_owned).collect()
    }

    /// What can be pressed and has no name.
    pub fn nameless(&self) -> Vec<&serde_json::Value> {
        let can_press = |node: &serde_json::Value| {
            let does = node["aria"]["on_action"].as_array();
            does.is_some_and(|does| does.iter().any(|act| act == "Click"))
        };
        let nodes = self.nodes().iter().filter(|(_, node)| can_press(node));
        let nameless = nodes.filter(|(id, _)| self.words(id).iter().all(String::is_empty));
        nameless.map(|(_, node)| node).collect()
    }

    /// All the words of the window.
    pub fn all(&self) -> Vec<String> {
        self.nodes().keys().flat_map(|id| self.words(id)).collect()
    }

    /// What is said when the keyboard comes to where it is now: the words of everything round it,
    /// from the outside in, and its own.
    pub fn on_the_way_in(&self) -> Vec<String> {
        let mut way = Vec::new();
        let mut inner = self.0["gpui_focus"].as_str();
        while let Some(id) = inner {
            way.push(self.words(id));
            let holds = |node: &serde_json::Value| {
                let children = node["children"].as_array();
                children.is_some_and(|children| children.iter().any(|child| child == id))
            };
            let outer = self.nodes().iter().find(|(_, node)| holds(node));
            inner = outer.map(|(id, _)| id.as_str());
        }
        way.into_iter().rev().flatten().collect()
    }

    /// The row or the line of a menu the arrows have come to.
    pub fn under_the_arrows(&self) -> Option<&serde_json::Value> {
        Some(&self.nodes()[self.0["active_descendant_focus"].as_str()?]["aria"])
    }
}

/// A started program with the page of the profiles in front.
pub struct Page {
    /// Runs only inside [`Self::settle`], so nothing happens behind the back of a test.
    runtime: Runtime,
    awaited: Arc<AtomicUsize>,
    pub window: VisualTestContext,
    core: Arc<dyn CommandBus>,
    pub shutdown: ShutdownSignal,
    data: TempDir,
}

impl Page {
    pub fn new(cx: &mut TestAppContext) -> Self {
        Self::on(hp_platform::os::computer, cx)
    }

    /// On another computer than the one the test runs on.
    pub fn on(computer: fn() -> Computer, cx: &mut TestAppContext) -> Self {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let awaited = Arc::new(AtomicUsize::new(0));
        let data = tempfile::tempdir().unwrap();
        let mut file = FileSettings::default();
        file.ui.language = Language::Ru;
        file.ui.theme = Theme::Light;
        let env = AppEnv {
            exe: data.path().join("hiddenpool.exe"),
            roots: DataRoots::new(data.path().to_path_buf(), AppMode::Portable),
            version: "1.2.3",
            commit: "",
            built_at: None,
        };
        let start = runtime.block_on(async {
            let clock = Arc::new(SystemClock);
            let store = Store::open(data.path(), clock.clone()).await.unwrap();
            let path = data.path().join("settings.toml");
            let settings = SettingsService::new(store.settings(), path, file, Settings::default());
            let view = settings.view().await;
            let engines = EngineIndex::sample().unwrap();
            let deps = CoreDeps::new(
                store,
                clock,
                settings,
                env.clone(),
                engines,
                computer,
                Arc::new(MemoryKeychain::default()),
            );
            // Nobody answers there: a test never goes to the internet.
            let deps = deps.with_geo_source("http://127.0.0.1:1").alone();
            let core = Core::start(deps).unwrap();
            Start {
                runtime: tokio::runtime::Handle::current(),
                shutdown: core.shutdown_signal().clone(),
                core: Arc::new(Counted {
                    core,
                    awaited: Arc::clone(&awaited),
                }),
                activations: mpsc::unbounded_channel().1,
                settings: view,
                env,
                notes: StartupNotes::default(),
                background: false,
                headless: true,
            }
        });
        let (core, shutdown) = (Arc::clone(&start.core), start.shutdown.clone());
        cx.update(|cx| launch(start, std::rc::Rc::default(), cx));
        cx.run_until_parked();
        let window = VisualTestContext::from_window(cx.windows()[0], cx);
        let mut page = Self {
            runtime,
            awaited,
            window,
            core,
            shutdown,
            data,
        };
        page.settle();
        page
    }

    /// Where the programs of the person in this test keep their settings.
    pub fn home(&self) -> std::path::PathBuf {
        self.data.path().join("home")
    }

    /// Lets the core, the disk and the interface answer each other. Real time passes for the
    /// first two and pretended time for the last.
    pub fn settle(&mut self) {
        // What follows an event of the core is told up to 80 ms later.
        const QUIET_ROUNDS: usize = 24;
        // Some answers come only at the end of something long.
        const PATIENCE: Duration = Duration::from_secs(10);
        let since = Instant::now();
        let mut quiet = 0;
        while quiet < QUIET_ROUNDS && since.elapsed() < PATIENCE {
            self.runtime
                .block_on(async { tokio::time::sleep(Duration::from_millis(15)).await });
            self.window
                .executor()
                .advance_clock(Duration::from_millis(50));
            self.window.run_until_parked();
            let is_quiet = self.awaited.load(Ordering::Relaxed) == 0;
            quiet = if is_quiet { quiet + 1 } else { 0 };
        }
    }

    /// Sends the key the way Windows does. The helper of GPUI would also type the character of
    /// `Enter` and `Tab` into the field, which Windows never does.
    pub fn key(&mut self, key: &'static str) {
        let os = self.window.update(|_, cx| cx.platform_info().os);
        self.window.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse_with_os(key, os).unwrap(),
            is_held: false,
            prefer_character_input: false,
        });
    }

    pub fn press(&mut self, key: &'static str) {
        self.key(key);
        self.settle();
    }

    /// Presses the key and lets it go: a button with the keyboard waits for both.
    pub fn tap(&mut self, key: &'static str) {
        self.key(key);
        let keystroke = Keystroke::parse(key).unwrap();
        self.window.simulate_event(KeyUpEvent { keystroke });
        self.settle();
    }

    /// Goes with `Tab` to the thing a screen reader calls so.
    pub fn tab_to(&mut self, name: &str) {
        // More times than there is anything to stop at.
        for _ in 0..60 {
            self.key("tab");
            self.window.run_until_parked();
            if self
                .told()
                .on_the_way_in()
                .last()
                .is_some_and(|last| last == name)
            {
                return;
            }
        }
        panic!("the keyboard does not come to {name}");
    }

    /// Chooses a line of the menu that this button opens.
    pub fn choose(&mut self, button: &'static str, line: &'static str) {
        self.click(button);
        assert!(self.is_seen("menu"), "something lies over the menu");
        self.click(line);
    }

    pub fn write(&mut self, text: &str) {
        self.window.simulate_input(text);
        self.settle();
    }

    pub fn ask<R: Request + Into<Command>>(&mut self, request: R) -> R::Output {
        let answer = self
            .window
            .update(|_, cx| Ui::global(cx).core.call(request));
        let output = self.runtime.block_on(answer).unwrap();
        self.settle();
        output
    }

    /// Somebody outside does this while the test goes on.
    pub fn spawn<T: Send + 'static>(
        &mut self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> tokio::task::JoinHandle<T> {
        self.runtime.spawn(work)
    }

    pub fn wait<T>(&mut self, work: tokio::task::JoinHandle<T>) -> T {
        let done = self.runtime.block_on(work).unwrap();
        self.settle();
        done
    }

    pub fn create(&mut self, name: &str, count: u32) -> Vec<ProfileCard> {
        self.create_on(None, name, count)
    }

    /// Without a `version` of the browser it is the one new profiles get.
    pub fn create_on(&mut self, version: Option<&str>, name: &str, count: u32) -> Vec<ProfileCard> {
        let request = json!({
            "name": name, "count": count, "engine": "aliasmode", "engine_version": version,
        });
        let request: ProfileCreate = serde_json::from_value(request).unwrap();
        self.ask(request).profiles
    }

    /// This version of the browser is installed from now on.
    pub fn put_browser(&mut self, version: &str) {
        let program = self.data.path().join("program");
        std::fs::write(&program, "program").unwrap();
        let engines = self.data.path().join(ENGINES);
        Packages::pretend_installed(&engines, &EngineId::ALIASMODE, version, &program).unwrap();
        self.window.update(|_, cx| {
            let engines = Ui::global(cx).engines.clone();
            engines.update(cx, EnginesStore::refresh);
        });
        self.settle();
    }

    /// Nobody answers there.
    pub fn proxy(&mut self, port: u16) -> RouteId {
        let way =
            json!({ "kind": "proxy", "protocol": "socks5", "host": "198.51.100.1", "port": port });
        let request = serde_json::from_value::<RouteCreate>(way).unwrap();
        self.ask(request).id
    }

    pub fn lists(&mut self) -> Lists {
        self.window
            .update(|_, cx| Ui::global(cx).profiles.read(cx).lists().clone())
    }

    pub fn names(&mut self) -> Vec<String> {
        let mut names: Vec<String> = self
            .lists()
            .profiles
            .iter()
            .map(|card| card.name.to_string())
            .collect();
        names.sort();
        names
    }

    pub fn shell(&mut self) -> Entity<Shell> {
        self.window.update(|window, cx| {
            let shell = Root::read(window, cx).view().clone();
            shell.downcast::<Shell>().unwrap()
        })
    }

    pub fn screen(&mut self) -> Entity<ProfilesScreen> {
        let shell = self.shell();
        self.window
            .update(|_, cx| shell.read(cx).profiles().clone())
    }

    pub fn go_to(&mut self, section: Section) {
        self.window.update(|_, cx| {
            Ui::global(cx).section.clone().update(cx, |open, cx| {
                *open = section;
                cx.notify();
            });
        });
        self.settle();
    }

    /// Where this element is. What was moving when it was last drawn has come to its place by now.
    pub fn bounds(&mut self, element: &'static str) -> Bounds<Pixels> {
        self.window.update(|window, _| window.refresh());
        self.window.run_until_parked();
        let bounds = self.window.debug_bounds(element);
        bounds.unwrap_or_else(|| panic!("there is no {element} on the screen"))
    }

    /// Presses the button with this id as the mouse does.
    pub fn click(&mut self, button: &'static str) {
        let place = self.bounds(button).center();
        self.window.simulate_click(place, Modifiers::default());
        self.settle();
    }

    /// A double click, with time enough for the first press to do its work.
    pub fn click_twice(&mut self, position: Point<Pixels>) {
        for click_count in [1, 2] {
            self.window.simulate_event(MouseDownEvent {
                position,
                click_count,
                ..MouseDownEvent::default()
            });
            self.window.simulate_event(MouseUpEvent {
                position,
                click_count,
                ..MouseUpEvent::default()
            });
            self.settle();
        }
    }

    /// Shows something as for a picture, without waiting for all the core has to say to it.
    pub fn stage(&mut self, act: impl FnOnce(&mut App)) {
        const ROUNDS: usize = 4;
        let cx: &TestAppContext = &self.window;
        cx.update(act);
        for _ in 0..ROUNDS {
            self.runtime
                .block_on(async { tokio::time::sleep(Duration::from_millis(2)).await });
            self.window
                .executor()
                .advance_clock(Duration::from_millis(200));
            self.window.run_until_parked();
        }
    }

    /// What a screen reader is given of the window.
    pub fn told(&mut self) -> Told {
        self.window.simulate_accessibility_activation();
        self.window.update(|window, _| window.refresh());
        self.window.run_until_parked();
        let tree = self
            .window
            .update(|window, _| window.debug_a11y_tree_json());
        Told(serde_json::from_str(&tree.unwrap()).unwrap())
    }

    /// Lets go of these files in the middle of the window.
    pub fn drop_files(&mut self, files: impl IntoIterator<Item = PathBuf>) {
        let paths = ExternalPaths(files.into_iter().collect());
        let size = self.window.update(|window, _| window.viewport_size());
        let position = point(size.width / 2., size.height / 2.);
        // After a key GPUI takes nothing for being under the pointer until the pointer has moved.
        self.window
            .simulate_mouse_move(position, None, Modifiers::default());
        let entered = FileDropEvent::Entered { position, paths };
        self.window.simulate_event(entered);
        self.window
            .simulate_event(FileDropEvent::Submit { position });
        self.settle();
    }

    /// Whether nothing is painted over this element, which has a ground of its own. A click does
    /// not tell: GPUI hands it out by another order than the one it paints in.
    pub fn is_seen(&mut self, element: &'static str) -> bool {
        const ROUNDING: Pixels = px(1.);
        let bounds = self.bounds(element);
        self.window.update(|window, _| {
            let scale = window.scale_factor();
            let (place, middle) = (bounds.dilate(ROUNDING), bounds.center().scale(scale));
            let mut quads = window.painted_quads();
            quads.retain(|quad| {
                let is_solid = quad
                    .background
                    .as_solid()
                    .is_some_and(|color| color.a >= 1.);
                is_solid && quad.bounds.contains(&middle)
            });
            let last = quads.iter().max_by_key(|quad| quad.order).unwrap();
            last.bounds.is_contained_within(&place.scale(scale))
        })
    }

    /// The names on screen, in the order of the list.
    pub fn shown(&mut self) -> Vec<String> {
        let screen = self.screen();
        self.window.update(|_, cx| screen.read(cx).shown())
    }

    /// The window is closed while the program goes on, and opened again.
    pub fn reopen(&mut self) {
        self.reopen_after(|_| {});
    }

    /// The same, and this happens meanwhile.
    pub fn reopen_after(&mut self, meanwhile: impl FnOnce(&mut App)) {
        self.window.update(|window, _| window.remove_window());
        self.settle();
        let cx: &TestAppContext = &self.window;
        cx.update(meanwhile);
        cx.update(super::window::show);
        cx.run_until_parked();
        self.window = VisualTestContext::from_window(cx.windows()[0], cx);
        self.settle();
    }

    pub fn quit(mut self) -> Left {
        self.window.update(|_, cx| super::quit(cx));
        self.ended()
    }

    /// The core ends the program by itself, as for an update.
    pub fn end_by_the_core(self) -> Left {
        let quits = hp_core::quit(&*self.core, &self.shutdown, Caller::System);
        self.runtime.block_on(quits);
        self.ended()
    }

    /// The last work of the core may take longer than everything else is quiet.
    fn ended(mut self) -> Left {
        let since = Instant::now();
        while !self.shutdown.is_triggered() {
            let is_soon = since.elapsed() < Duration::from_secs(30);
            assert!(is_soon, "the program does not end");
            self.settle();
        }
        self.left()
    }

    /// The system ends the program and does not wait for anything it does later, as Windows does
    /// when it shuts down.
    pub fn end_with_the_system(self) -> Left {
        let cx: &TestAppContext = &self.window;
        cx.update(|cx| super::end_with_the_system(cx));
        // Answers come from another thread now: the runtime of the program has its own.
        cx.executor().allow_parking();
        std::thread::scope(|scope| {
            scope.spawn(|| self.runtime.block_on(self.shutdown.wait()));
            cx.quit();
        });
        self.left()
    }

    fn left(self) -> Left {
        let opened = Store::open(self.data.path(), Arc::new(SystemClock));
        self.runtime.block_on(async {
            let store = opened.await.unwrap();
            Left {
                profiles: store.profiles().list(false).await.unwrap(),
                routes: store.routes().list().await.unwrap(),
            }
        })
    }

    /// How many toasts there are on the screen.
    pub fn toasts(&mut self) -> usize {
        self.window
            .update(|window, cx| window.notifications(cx).len())
    }

    pub fn has_dialog(&mut self) -> bool {
        self.window.update(Window::has_active_dialog)
    }
}
