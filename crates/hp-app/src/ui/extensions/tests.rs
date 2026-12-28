//! The page of extensions as a person uses it.
#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use gpui_kit::TestAppContext;
use hp_domain::command::extensions::{
    ExtensionAdd, ExtensionList, ExtensionSetCreate, ProfileExtensions,
};
use hp_domain::extension::Chosen;
use hp_domain::profile::{GroupName, ProfileCard};
use hp_domain::session::{LaunchProblem, SessionState};

use crate::ui::profiles::opening;
use crate::ui::section::Section;
use crate::ui::testing::Page;
use crate::ui::{Ui, extensions};

/// An extension for this browser in a folder of the test.
fn folder(root: &std::path::Path, name: &str, for_firefox: bool) -> String {
    let version = if for_firefox { 2 } else { 3 };
    write(
        root,
        name,
        &serde_json::json!({ "manifest_version": version }),
    )
}

fn write(root: &std::path::Path, name: &str, more: &serde_json::Value) -> String {
    let folder = root.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let mut manifest = serde_json::json!({ "name": name, "version": "1.0",
        "permissions": ["cookies"] });
    for (key, value) in more.as_object().unwrap() {
        manifest[key] = value.clone();
    }
    std::fs::write(folder.join("manifest.json"), manifest.to_string()).unwrap();
    folder.display().to_string()
}

fn chosen(page: &mut Page) -> Vec<Chosen> {
    let lists = page.lists();
    let mut cards: Vec<_> = lists.profiles.iter().collect();
    cards.sort_by_key(|card| card.name.to_string());
    cards
        .into_iter()
        .map(|card| card.extensions.clone())
        .collect()
}

#[gpui_kit::test]
fn a_person_adds_an_extension_and_gives_it_to_a_profile(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let root = tempfile::tempdir().unwrap();
    page.go_to(Section::Extensions);
    page.click("add-extension");
    page.write(&folder(root.path(), "Notes", false));
    page.press("enter");
    // Its window is open, and the main button gives it away.
    page.click("extension-give");
    assert!(page.has_dialog());
    page.write("Shop");
    page.press("down");
    page.press("enter");
    assert!(!page.has_dialog());
    let all = page.ask(ExtensionList {}).extensions;
    assert_eq!(all.len(), 1);
    assert_eq!(chosen(&mut page)[0].added, [all[0].id]);

    // Its window is about it all the time, and goes with it.
    assert!(page.window.debug_bounds("extension-give").is_some());

    // Its menu leads to the profiles that have it, and only to them.
    page.create("Other", 1);
    page.click("extension-more");
    page.press("down");
    page.press("enter");
    assert_eq!(page.shown(), ["Shop"]);
}

/// Neither the place of a line in the list nor the number of profiles is what it is called.
#[gpui_kit::test]
fn a_number_finds_only_the_profiles_that_have_it_in_their_name(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let shops = page.create("Shop", 30);
    let root = tempfile::tempdir().unwrap();
    let source = folder(root.path(), "Notes", false);
    let notes = page.ask(ExtensionAdd { source }).id;
    for typed in ["5", "30", "Shop 7"] {
        page.window.update(|window, cx| {
            extensions::give(extensions::Gift::Extension(notes), window, cx);
        });
        page.write(typed);
        page.press("enter");
        let lists = page.lists();
        let has_it = |card: &&ProfileCard| card.extensions.added.contains(&notes);
        let given: Vec<_> = lists.profiles.iter().filter(has_it).collect();
        let names: Vec<_> = given.iter().map(|card| card.name.as_str()).collect();
        let name = format!("Shop {}", typed.trim_start_matches("Shop "));
        assert_eq!(names, [name], "{typed}");
        page.ask(ProfileExtensions {
            profile_ids: shops.iter().map(|card| card.id).collect(),
            remove: vec![notes],
            ..ProfileExtensions::default()
        });
    }
}

#[gpui_kit::test]
fn ticks_at_a_profile_count_at_once(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let root = tempfile::tempdir().unwrap();
    for (name, for_firefox) in [("Notes", false), ("Fox", true)] {
        page.ask(ExtensionAdd {
            source: folder(root.path(), name, for_firefox),
        });
    }
    page.settle();
    let all = page.ask(ExtensionList {}).extensions;
    let find = |name: &str| {
        let found = all.iter().find(|card| card.description.name.first == name);
        found.unwrap().id
    };
    let profile = page.lists().profiles[0].clone();
    page.window.update(|window, cx| {
        extensions::for_profiles(vec![profile.id], window, cx);
        let shown = Ui::global(cx).extensions.read(cx).cards().len();
        assert_eq!(shown, 2);
    });
    page.settle();
    // Only what its browser can take is offered.
    let (ours, other) = if hp_domain::extension::Family::of(&profile.engine)
        == hp_domain::extension::Family::Chromium
    {
        (find("Notes"), find("Fox"))
    } else {
        (find("Fox"), find("Notes"))
    };
    let line = |id| &*format!("tick-{id}").leak();
    assert!(page.window.debug_bounds(line(other)).is_none());
    page.click(line(ours));
    assert_eq!(chosen(&mut page)[0].added, [ours]);
    page.click(line(ours));
    assert_eq!(chosen(&mut page)[0], Chosen::default());
}

#[gpui_kit::test]
fn a_new_set_is_filled_at_once_and_brings_its_extensions_to_a_profile(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let root = tempfile::tempdir().unwrap();
    page.ask(ExtensionAdd {
        source: folder(root.path(), "Notes", false),
    });
    let notes = page.ask(ExtensionList {}).extensions[0].id;
    page.go_to(Section::Extensions);
    page.click("extension-sets-open");
    page.write("Wallets");
    page.press("enter");
    assert!(page.has_dialog(), "an empty set asks what goes into it");
    page.click(&*format!("tick-{notes}").leak());
    page.click("ticks-done");
    let sets = page.ask(ExtensionList {}).sets;
    assert_eq!(sets[0].extensions, [notes]);

    let id = page.lists().profiles[0].id;
    page.window
        .update(|window, cx| extensions::for_profiles(vec![id], window, cx));
    page.settle();
    page.click(&*format!("tick-set-{}", sets[0].id).leak());
    let chosen = chosen(&mut page).remove(0);
    assert_eq!(chosen.sets, [sets[0].id]);
    assert_eq!(chosen.all(&sets), [notes]);
}

#[gpui_kit::test]
fn an_extension_that_may_change_the_proxy_is_asked_about(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let id = page.lists().profiles[0].id;
    let names = vec!["Switch".to_owned()];
    page.window.update(|_, cx| {
        let profiles = Ui::global(cx).profiles.clone();
        let problem = LaunchProblem::ForeignExtensions { names };
        profiles.update(cx, |profiles, cx| profiles.pretend_failed(problem, cx));
        let button = opening::button(profiles.read(cx).lists().session(id), false);
        opening::press(button.press, vec![id], cx);
    });
    page.window.run_until_parked();
    page.click("confirm-yes");
    // It goes on to open. There is no browser in this test, and that is as far as it gets.
    let missing = SessionState::Failed(LaunchProblem::NotInstalled);
    assert_eq!(page.lists().session(id), Some(&missing));
}

#[gpui_kit::test]
fn an_extension_for_a_newer_browser_cannot_be_ticked(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let root = tempfile::tempdir().unwrap();
    let future = serde_json::json!({ "manifest_version": 3, "minimum_chrome_version": "900" });
    page.ask(ExtensionAdd {
        source: write(root.path(), "Future", &future),
    });
    page.ask(ExtensionAdd {
        source: folder(root.path(), "Notes", false),
    });
    let all = page.ask(ExtensionList {}).extensions;
    let find = |name: &str| all.iter().find(|card| card.description.name.first == name);
    let id = page.lists().profiles[0].id;
    page.window
        .update(|window, cx| extensions::for_profiles(vec![id], window, cx));
    page.settle();
    let line = |name: &str| &*format!("tick-{}", find(name).unwrap().id).leak();
    page.click(line("Future"));
    assert_eq!(chosen(&mut page)[0], Chosen::default());
    // The keyboard ticks as well as the mouse: the first line that can be ticked is next.
    page.click(line("Notes"));
    page.press("space");
    page.press("space");
    assert_eq!(chosen(&mut page)[0].added, [find("Notes").unwrap().id]);
}

impl Page {
    fn library(&mut self) -> usize {
        self.ask(ExtensionList {}).extensions.len()
    }
}

#[gpui_kit::test]
fn a_window_goes_with_its_extension(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let root = tempfile::tempdir().unwrap();
    page.ask(ExtensionAdd {
        source: folder(root.path(), "Notes", false),
    });
    page.go_to(Section::Extensions);
    page.press("home");
    page.press("enter");
    page.click("extension-more");
    page.press("end");
    page.press("enter");
    page.click("confirm-yes");
    assert_eq!(page.library(), 0);
    assert!(page.window.debug_bounds("card-close").is_none());
    // Nothing lies over the page any more.
    page.click("add-extension");
    assert!(page.window.debug_bounds("card-close").is_some());
}

/// The button that brings the rows back goes itself, and the keyboard must not go with it.
#[gpui_kit::test]
fn the_keyboard_is_in_the_list_after_a_search_that_found_nothing(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let root = tempfile::tempdir().unwrap();
    page.ask(ExtensionAdd {
        source: folder(root.path(), "Notes", false),
    });
    page.go_to(Section::Extensions);
    page.press("secondary-f");
    page.write("nothing like it");
    page.click("empty-action");
    page.press("enter");
    assert!(page.window.debug_bounds("card-close").is_some());
}

#[gpui_kit::test]
fn every_package_that_is_dropped_is_added(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.go_to(Section::Extensions);
    let root = tempfile::tempdir().unwrap();
    let drop_files = |page: &mut Page, names: &[&str]| {
        page.drop_files(names.iter().map(|name| root.path().join(name)));
        page.window.debug_bounds("card-close").is_some()
    };
    for name in ["Notes", "Tabs"] {
        folder(root.path(), name, false);
    }
    assert!(!drop_files(&mut page, &["Notes", "Tabs"]));
    assert_eq!(page.library(), 2);
    // The window stays to tell which one is no extension.
    folder(root.path(), "Clock", false);
    assert!(drop_files(&mut page, &["Clock", "nothing"]));
    assert_eq!(page.library(), 3);
}

/// The core has not answered yet when the person goes on.
#[gpui_kit::test]
fn what_is_given_while_something_is_added_is_not_lost(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let root = tempfile::tempdir().unwrap();
    let [notes, tabs, clock] =
        ["Notes", "Tabs", "Clock"].map(|name| folder(root.path(), name, false));
    page.go_to(Section::Extensions);
    page.click("add-extension");
    page.write(&notes);
    page.key("enter");
    let shell = page.shell();
    page.window.update(|window, cx| {
        let screen = shell.read(cx).extensions().clone();
        screen.update(cx, |screen, cx| screen.take(vec![tabs], window, cx));
    });
    page.key("secondary-a");
    page.window.simulate_input(&clock);
    page.settle();
    assert_eq!(page.library(), 2);
    page.click("add-extension");
    page.press("enter");
    assert_eq!(page.library(), 3);
}

#[gpui_kit::test]
fn a_refusal_is_told_when_the_window_is_closed(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.go_to(Section::Extensions);
    page.click("add-extension");
    page.write("nothing");
    page.key("enter");
    page.press("escape");
    assert_eq!((page.library(), page.toasts()), (0, 1));
    // While the window is open, the refusal stands in it.
    page.click("add-extension");
    page.press("enter");
    assert_eq!(page.toasts(), 1);
}

#[gpui_kit::test]
fn a_set_is_made_once(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.go_to(Section::Extensions);
    let shell = page.shell();
    page.window.update(|window, cx| {
        let screen = shell.read(cx).extensions().clone();
        screen.update(cx, |screen, cx| screen.show_sets(window, cx));
    });
    page.write("Wallets");
    page.key("enter");
    page.key("enter");
    page.window.simulate_input(" 2");
    page.settle();
    assert_eq!(page.ask(ExtensionList {}).sets.len(), 1);
    // The library is empty, so nothing asks what goes into the set, and the next name is there.
    page.press("enter");
    let names = page.ask(ExtensionList {}).sets.into_iter();
    let names: Vec<_> = names.map(|set| set.name.to_string()).collect();
    assert_eq!(names, ["Wallets", "Wallets 2"]);
}

/// The core has not answered to the first tick yet when the second one is made.
#[gpui_kit::test]
fn quick_ticks_do_not_undo_each_other(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let root = tempfile::tempdir().unwrap();
    let ids = ["Notes", "Tabs"].map(|name| {
        let source = folder(root.path(), name, false);
        page.ask(ExtensionAdd { source }).id
    });
    let set = page.ask(ExtensionSetCreate {
        name: GroupName::new("Work").unwrap(),
        extension_ids: Vec::new(),
    });
    page.window.update(|_, cx| {
        let store = Ui::global(cx).extensions.clone();
        store.update(cx, |store, cx| {
            for id in ids {
                store.tick(set.id, id, true, cx);
            }
        });
    });
    page.settle();
    let sets = page.ask(ExtensionList {}).sets;
    assert_eq!(sets[0].extensions, ids);
}
