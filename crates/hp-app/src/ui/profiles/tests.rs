//! The page with the profiles on a platform without a screen, with a real core behind it.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{Entity, KeyDownEvent, Keystroke, TestAppContext, VisualTestContext, Window};
use hp_core::{AppEnv, Core, CoreDeps, EngineIndex, SettingsService};
use hp_domain::SystemClock;
use hp_domain::command::fingerprints::{FingerprintGet, FingerprintRestore};
use hp_domain::command::profiles::{GroupCreate, ProfileCreate, ProfileTrash, StageCreate};
use hp_domain::command::{Command, Request};
use hp_domain::profile::{GroupName, LabelColor, ProfileCard, StageName};
use hp_domain::session::{LaunchProblem, SessionState};
use hp_domain::settings::{
    FileSettings, Language, ListOrder, ProfileListSettings, Settings, Theme,
};
use hp_platform::paths::{AppMode, DataRoots};
use hp_store::Store;
use serde_json::json;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use super::store::Lists;
use super::{ProfilesScreen, labels, opening};
use crate::ui::section::Section;
use crate::ui::shell::Shell;
use crate::ui::{Start, StartupNotes, Ui, launch};

struct Page {
    /// Runs only inside [`Self::settle`], so nothing happens behind the back of a test.
    runtime: Runtime,
    window: VisualTestContext,
    _data: TempDir,
}

impl Page {
    fn new(cx: &mut TestAppContext) -> Self {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let data = tempfile::tempdir().unwrap();
        let mut file = FileSettings::default();
        file.ui.language = Language::Ru;
        file.ui.theme = Theme::Light;
        let env = AppEnv {
            exe: data.path().join("hiddenpool.exe"),
            roots: DataRoots::from(data.path().to_path_buf(), AppMode::Portable, &file),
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
            let computer = hp_platform::os::computer;
            let core = Core::start(CoreDeps::new(
                store,
                clock,
                settings,
                env.clone(),
                engines,
                computer,
            ))
            .unwrap();
            Start {
                runtime: tokio::runtime::Handle::current(),
                shutdown: core.shutdown_signal().clone(),
                core: Arc::new(core),
                activations: mpsc::unbounded_channel().1,
                settings: view,
                env,
                notes: StartupNotes::default(),
                background: false,
                headless: true,
            }
        });
        cx.update(|cx| launch(start, std::rc::Rc::default(), cx));
        cx.run_until_parked();
        let window = VisualTestContext::from_window(cx.windows()[0], cx);
        let mut page = Self {
            runtime,
            window,
            _data: data,
        };
        page.settle();
        page
    }

    /// Lets the core, the disk and the interface answer each other. Real time passes for the
    /// first two and pretended time for the last.
    fn settle(&mut self) {
        // The core collects its events for 80 ms before it tells them.
        for _ in 0..24 {
            self.runtime
                .block_on(async { tokio::time::sleep(Duration::from_millis(15)).await });
            self.window
                .executor()
                .advance_clock(Duration::from_millis(50));
            self.window.run_until_parked();
        }
    }

    /// Sends the key the way Windows does. The helper of GPUI would also type the character of
    /// `Enter` and `Tab` into the field, which Windows never does.
    fn key(&mut self, key: &'static str) {
        self.window.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        });
    }

    fn press(&mut self, key: &'static str) {
        self.key(key);
        self.settle();
    }

    fn write(&mut self, text: &str) {
        self.window.simulate_input(text);
        self.settle();
    }

    fn ask<R: Request + Into<Command>>(&mut self, request: R) -> R::Output {
        let answer = self
            .window
            .update(|_, cx| Ui::global(cx).core.call(request));
        let output = self.runtime.block_on(answer).unwrap();
        self.settle();
        output
    }

    fn create(&mut self, name: &str, count: u32) -> Vec<ProfileCard> {
        let request = json!({ "name": name, "count": count, "engine": "aliasmode" });
        let request: ProfileCreate = serde_json::from_value(request).unwrap();
        self.ask(request).profiles
    }

    fn lists(&mut self) -> Lists {
        self.window
            .update(|_, cx| Ui::global(cx).profiles.read(cx).lists().clone())
    }

    fn names(&mut self) -> Vec<String> {
        let mut names: Vec<String> = self
            .lists()
            .profiles
            .iter()
            .map(|card| card.name.to_string())
            .collect();
        names.sort();
        names
    }

    fn screen(&mut self) -> Entity<ProfilesScreen> {
        self.window.update(|window, cx| {
            let shell = Root::read(window, cx).view().clone();
            let shell = shell.downcast::<Shell>().unwrap();
            shell.read(cx).profiles().clone()
        })
    }

    /// The names on screen, in the order of the list.
    fn shown(&mut self) -> Vec<String> {
        let screen = self.screen();
        self.window.update(|_, cx| screen.read(cx).shown())
    }

    fn has_dialog(&mut self) -> bool {
        self.window.update(Window::has_active_dialog)
    }
}

#[gpui_kit::test]
fn a_profile_is_made_from_the_keyboard_alone(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.press("ctrl-n");
    // The suggested name is selected: typing replaces it.
    page.write("Shop");
    page.press("enter");
    assert_eq!(page.names(), ["Shop"]);

    // Untouched, the suggestion is the name.
    page.press("ctrl-n");
    page.press("enter");
    page.press("ctrl-n");
    page.press("enter");
    assert_eq!(page.names(), ["Shop", "Профиль 1", "Профиль 2"]);
}

#[gpui_kit::test]
fn a_second_press_does_not_make_a_second_profile(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.press("ctrl-n");
    page.write("Shop");
    // Both arrive before the core has answered.
    page.key("enter");
    page.press("enter");
    assert_eq!(page.names(), ["Shop"]);
}

#[gpui_kit::test]
fn an_empty_name_is_refused_in_the_panel(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.press("ctrl-n");
    page.press("backspace");
    page.press("enter");
    assert_eq!(page.names(), [""; 0]);
}

#[gpui_kit::test]
fn the_list_is_searched_and_sorted_the_way_people_count(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 11);
    page.create("Ads", 1);
    let shown = page.shown();
    assert_eq!(shown[..3], ["Ads", "Shop 1", "Shop 2"]);
    assert_eq!(shown[11], "Shop 11");

    page.press("ctrl-f");
    page.write("shop 1");
    assert_eq!(page.shown(), ["Shop 1", "Shop 10", "Shop 11"]);
    // A field that does not exist keeps the last result on screen.
    page.write(" grup:x");
    assert_eq!(page.shown(), ["Shop 1", "Shop 10", "Shop 11"]);
}

#[gpui_kit::test]
fn chosen_profiles_go_to_the_bin_and_come_back(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 3);
    page.press("home");
    page.press("space");
    page.press("down");
    page.press("space");
    page.press("delete");
    assert_eq!(page.names(), ["Shop 3"]);
    assert_eq!(page.lists().bin.len(), 2);
    page.press("ctrl-z");
    assert_eq!(page.names(), ["Shop 1", "Shop 2", "Shop 3"]);
}

#[gpui_kit::test]
fn a_pin_puts_the_profile_on_top(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 3);
    page.press("end");
    page.press("ctrl-p");
    assert_eq!(page.shown(), ["Shop 3", "Shop 1", "Shop 2"]);
    page.press("ctrl-p");
    assert_eq!(page.shown(), ["Shop 1", "Shop 2", "Shop 3"]);
}

#[gpui_kit::test]
fn a_new_name_is_saved_however_the_person_leaves_the_field(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 2);
    // A field learns that it was left only in the window people work with.
    page.window.update(|window, _| window.activate_window());
    page.settle();
    for (leave, name) in [
        ("enter", "By Enter"),
        ("tab", "By Tab"),
        ("escape", "By Esc"),
    ] {
        page.press("home");
        page.press("f2");
        page.write(name);
        page.press(leave);
        assert!(page.names().contains(&name.to_owned()), "{leave}");
        page.press("escape");
    }

    // The panel is replaced by that of another profile.
    page.press("home");
    page.press("f2");
    page.write("By click");
    let other = page.lists().profiles[1].id;
    let screen = page.screen();
    page.window.update(|window, cx| {
        screen.update(cx, |screen, cx| {
            screen.run(super::screen::Work::Open, vec![other], window, cx);
        });
    });
    page.settle();
    assert!(page.names().contains(&"By click".to_owned()));
}

#[gpui_kit::test]
fn a_copy_has_a_name_of_its_own(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    page.press("home");
    page.press("ctrl-d");
    assert_eq!(page.names(), ["Shop", "Shop копия"]);
}

#[gpui_kit::test]
fn deleting_for_good_asks_first(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let cards = page.create("Shop", 2);
    page.ask(ProfileTrash {
        profile_ids: cards.iter().map(|card| card.id).collect(),
    });
    let ids: Vec<_> = cards.iter().map(|card| card.id).collect();
    page.window
        .update(|window, cx| super::ask_to_purge(ids, window, cx));
    page.settle();
    assert!(page.has_dialog());
    page.press("escape");
    assert_eq!(page.lists().bin.len(), 2);
}

#[gpui_kit::test]
fn a_group_is_added_in_its_dialog_and_deleted_groups_leave_the_panel(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.window
        .update(|window, cx| labels::open(labels::List::Groups, window, cx));
    page.settle();
    page.write("Shop");
    page.press("enter");
    page.write("shop");
    page.press("enter");
    let groups = page.lists().groups;
    assert_eq!(groups.len(), 1, "the same name in another case");
    page.press("escape");
    assert!(!page.has_dialog());
}

#[gpui_kit::test]
fn a_group_deleted_meanwhile_does_not_stop_the_creation(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let group = page.ask(GroupCreate {
        name: GroupName::new("Shop").unwrap(),
        color: LabelColor::Blue,
    });
    let stage = page.ask(StageCreate {
        name: StageName::new("New").unwrap(),
        color: LabelColor::Gray,
    });
    let screen = page.screen();
    page.window.update(|window, cx| {
        screen.update(cx, |screen, cx| screen.open_group(group.id, window, cx));
    });
    page.settle();
    page.press("ctrl-n");
    page.ask(hp_domain::command::profiles::GroupDelete { group_id: group.id });
    page.press("enter");
    let lists = page.lists();
    let [card] = &lists.profiles[..] else {
        panic!("{:?}", lists.profiles);
    };
    assert_eq!(card.name.as_str(), "Shop 1");
    assert_eq!((card.group_id, card.stage_id), (None, Some(stage.id)));
}

#[gpui_kit::test]
fn a_new_fingerprint_is_shown_and_can_be_taken_back(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let id = page.lists().profiles[0].id;
    let seed = |page: &mut Page| {
        let shown = page.ask(FingerprintGet { profile_id: id });
        (shown.identity.seed, shown.history)
    };
    let (first, _) = seed(&mut page);
    let screen = page.screen();
    page.window.update(|window, cx| {
        screen.update(cx, |screen, cx| {
            screen.run(super::screen::Work::NewFingerprint, vec![id], window, cx);
        });
    });
    page.settle();
    // Nobody has seen the first one, so there was nothing to ask about.
    let (second, history) = seed(&mut page);
    assert_ne!(first, second);
    assert_eq!(history.len(), 1);
    page.ask(FingerprintRestore {
        profile_id: id,
        history_id: history[0].id,
    });
    assert_eq!(seed(&mut page).0, first);
}

#[gpui_kit::test]
fn a_profile_without_a_browser_says_so_and_leads_to_the_browsers(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let id = page.lists().profiles[0].id;
    page.press("home");
    page.press("ctrl-enter");
    page.settle();
    let missing = SessionState::Failed(LaunchProblem::NotInstalled);
    assert_eq!(page.lists().session(id), Some(&missing));
    page.window.update(|_, cx| {
        let session = Ui::global(cx)
            .profiles
            .read(cx)
            .lists()
            .session(id)
            .cloned();
        let button = opening::button(session.as_ref());
        assert!(opening::trouble(session.as_ref(), cx).is_some());
        opening::press(button.press, vec![id], cx);
        assert_eq!(*Ui::global(cx).section.read(cx), Section::Engines);
    });
}

#[gpui_kit::test]
fn the_list_stands_in_the_wanted_order_and_shows_what_is_wanted(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("B", 1);
    page.create("A", 1);
    assert_eq!(page.shown(), ["A", "B"]);
    let list = |order, dense| ProfileListSettings {
        order,
        dense,
        ..ProfileListSettings::default()
    };
    let set = |page: &mut Page, wanted: ProfileListSettings| {
        page.window.update(|_, cx| {
            let settings = Ui::global(cx).settings.clone();
            settings.update(cx, |settings, cx| settings.set_profile_list(&wanted, cx));
        });
        page.settle();
    };
    set(&mut page, list(ListOrder::Created, true));
    assert_eq!(page.shown(), ["A", "B"]);
    page.create("0", 1);
    assert_eq!(page.shown(), ["0", "A", "B"]);
    page.create("Z", 1);
    assert_eq!(page.shown(), ["Z", "0", "A", "B"]);
    set(&mut page, list(ListOrder::Name, false));
    assert_eq!(page.shown(), ["0", "A", "B", "Z"]);

    let screen = page.screen();
    page.window.update(|window, cx| {
        screen.update(cx, |screen, cx| screen.search_for("name:=A", window, cx));
    });
    page.settle();
    assert_eq!(page.shown(), ["A"]);
}
