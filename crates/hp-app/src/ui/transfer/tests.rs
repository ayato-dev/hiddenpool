//! Files with profiles and cookies as a person meets them.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use std::path::{Path, PathBuf};

use gpui_kit::TestAppContext;
use hp_domain::command::profiles::{
    GroupCreate, ProfilePatch, ProfilePurge, ProfileTrash, ProfileUpdate,
};
use hp_domain::command::routes::{LineResult, RouteDelete, RouteImport, RouteList};
use hp_domain::command::upkeep::BackupList;
use hp_domain::profile::{GroupName, LabelColor, Note, ProfileCard};
use hp_domain::session::{Session, SessionState};
use hp_domain::{ProfileId, RouteId};
use serde_json::json;

use crate::ui::profiles::entries;
use crate::ui::settings_screen::{Part, show_part};
use crate::ui::settings_store::SettingsStore;
use crate::ui::testing::Page;
use crate::ui::{Ui, cookies, ends_with_the_program};

/// The switches of what goes along.
const BROWSER_DATA: &str = "file-part-0";
const DOWNLOADS: &str = "file-part-1";
const PROXIES: &str = "file-part-2";
const LABELS: &str = "file-part-4";
const PASSWORD: &str = "seven quiet lamps under water";

impl Page {
    fn export(&mut self, ids: Vec<ProfileId>) {
        self.window
            .update(|window, cx| super::ask_to_export(ids, window, cx));
        self.settle();
        assert!(self.has_dialog());
    }

    fn add_proxy(&mut self, address: &str) -> RouteId {
        let text = json!({ "text": format!("socks5://{address}") });
        let request: RouteImport = serde_json::from_value(text).unwrap();
        let mut routes = self.ask(request).lines.into_iter();
        match routes.next().map(|line| line.result) {
            Some(LineResult::New {
                route_id: Some(id), ..
            }) => id,
            other => panic!("{other:?}"),
        }
    }

    /// Nothing is left of the profile and of the proxies.
    fn forget(&mut self, id: ProfileId) {
        let ids = vec![id];
        self.ask(ProfileTrash {
            profile_ids: ids.clone(),
        });
        self.ask(ProfilePurge { profile_ids: ids });
        let mut routes = self.ask(RouteList {}).items;
        routes.retain(|route| route.id != RouteId::DIRECT);
        if !routes.is_empty() {
            self.ask(RouteDelete {
                route_ids: routes.iter().map(|route| route.id).collect(),
                reassign_to: None,
            });
        }
        self.settle();
    }

    /// The person chooses this place in the window of Windows.
    fn save_as(&mut self, path: &Path) {
        let path = path.to_path_buf();
        self.window
            .simulate_new_path_selection(move |_| Some(path.clone()));
        self.is_done();
    }

    fn open_file(&mut self, path: PathBuf) {
        self.window
            .update(|window, cx| super::open_file(path, window, cx));
        self.settle();
    }

    /// The bar with the progress goes away at the end.
    fn is_done(&mut self) {
        for _ in 0..40 {
            self.settle();
            let is_at_work = self
                .window
                .update(|_, cx| Ui::global(cx).transfer.read(cx).now.is_some());
            if !is_at_work {
                // On a slow computer the lists may still be on their way.
                self.settle();
                return;
            }
        }
        assert!(self.has_dialog(), "it is still at work");
    }
}

#[gpui_kit::test]
fn a_profile_is_saved_and_comes_back(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let card = page.create("Shop", 1).remove(0);
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("shop.hiddenpool");
    page.export(vec![card.id]);
    for (password, why) in [
        ("", "without a password everybody could read it"),
        ("short", "the core does not take a short one"),
        (PASSWORD, "the person chooses the place first"),
    ] {
        for _ in 0..2 {
            page.press("secondary-a");
            page.write(password);
            page.press("enter");
        }
        assert!(page.has_dialog(), "{why}");
        // Over the eye back to the first field.
        page.press("shift-tab");
        page.press("shift-tab");
    }
    page.save_as(&file);
    assert!(!page.has_dialog());
    assert!(file.exists());

    let ids = vec![card.id];
    page.ask(ProfileTrash {
        profile_ids: ids.clone(),
    });
    page.ask(ProfilePurge { profile_ids: ids });
    assert_eq!(page.names(), [] as [&str; 0]);
    page.open_file(file.clone());
    page.write("eight quiet lamps under water");
    page.press("enter");
    page.write(PASSWORD);
    page.press("enter");
    page.click("import-add");
    page.is_done();
    assert_eq!(page.names(), ["Shop"]);

    // A second time there is nothing to choose.
    page.open_file(file);
    page.write(PASSWORD);
    page.press("enter");
    page.click("import-add");
    assert!(page.has_dialog(), "nothing is chosen, so nothing happens");
    page.press("escape");
    assert!(!page.has_dialog());
}

#[gpui_kit::test]
fn settings_need_no_password(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let ids = page.create("Shop", 3).iter().map(|card| card.id).collect();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("three.hiddenpool");
    page.export(ids);
    page.click("export-go-on");
    assert!(page.has_dialog(), "sign-ins do not go without a password");
    assert!(page.window.debug_bounds(DOWNLOADS).is_some());
    page.click(BROWSER_DATA);
    assert!(
        page.window.debug_bounds(DOWNLOADS).is_none(),
        "nothing to choose"
    );
    page.click("export-go-on");
    page.save_as(&file);
    assert!(file.exists() && !page.has_dialog());

    std::fs::write(&file, "something else").unwrap();
    page.open_file(file);
    assert!(page.has_dialog(), "the person hears what is wrong with it");
    page.click("import-cancel");
    assert!(!page.has_dialog());
}

/// Saves a profile with a proxy and a note, and deletes both the profile and the proxy.
fn a_file_with_a_proxy(page: &mut Page, file: &Path, left: &[&'static str]) {
    let card = page.create("Shop", 1).remove(0);
    let route = page.add_proxy("198.51.100.7:1080");
    let patch = ProfilePatch {
        route_id: Some(route),
        note: Some(Note::new("a note").unwrap()),
        ..ProfilePatch::default()
    };
    page.ask(ProfileUpdate {
        profile_id: card.id,
        patch,
    });
    page.settle();
    page.export(vec![card.id]);
    for part in left {
        page.click(part);
    }
    page.click("export-go-on");
    page.save_as(file);
    page.forget(card.id);
}

fn only_card(page: &mut Page) -> ProfileCard {
    let cards = page
        .window
        .update(|_, cx| entries::lists(cx).profiles.clone());
    assert_eq!(cards.len(), 1);
    cards[0].clone()
}

#[gpui_kit::test]
fn a_profile_goes_with_its_proxy_or_without(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("shop.hiddenpool");
    let mut page = Page::new(cx);
    for (left, routes, note) in [
        (&[BROWSER_DATA][..], 1, "a note"),
        (&[BROWSER_DATA, PROXIES], 0, "a note"),
        (&[BROWSER_DATA, PROXIES, LABELS], 0, ""),
    ] {
        a_file_with_a_proxy(&mut page, &file, left);
        page.open_file(file.clone());
        page.click("import-add");
        page.is_done();
        let card = only_card(&mut page);
        assert_eq!(card.note.as_str(), note);
        assert_eq!(card.route_id == RouteId::DIRECT, routes == 0);
        assert_eq!(page.ask(RouteList {}).items.len(), routes + 1);
        page.forget(card.id);
    }
}

#[gpui_kit::test]
fn whoever_takes_a_profile_in_gives_it_a_proxy_and_a_group(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("shop.hiddenpool");
    let mut page = Page::new(cx);
    a_file_with_a_proxy(&mut page, &file, &[BROWSER_DATA]);
    let own = page.add_proxy("203.0.113.9:1080");
    let group = page.ask(GroupCreate {
        name: GroupName::new("Mine").unwrap(),
        color: LabelColor::Red,
    });
    page.settle();

    page.open_file(file);
    // The file has a proxy: that one, none, or one from here.
    page.choose("import-proxies", "menu-2");
    page.press("escape");
    assert!(
        page.has_dialog(),
        "the way out of the list leads to the file"
    );
    page.choose("import-proxies", "menu-2");
    page.write("203.0.113.9");
    page.press("enter");
    assert!(page.has_dialog(), "back in the window with the file");
    page.choose("import-group", "menu-1");
    page.click(LABELS);
    page.click("import-add");
    page.is_done();
    assert!(!page.has_dialog());
    let card = only_card(&mut page);
    assert_eq!((card.route_id, card.group_id), (own, Some(group.id)));
    assert_eq!(card.note.as_str(), "");
    assert_eq!(page.ask(RouteList {}).items.len(), 2);
}

#[gpui_kit::test]
fn cookies_wait_for_something_to_load(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1).remove(0).id;
    page.window
        .update(|window, cx| cookies::run(cookies::Work::Load, id, window, cx));
    page.settle();
    page.click("cookies-load");
    assert!(page.has_dialog(), "there is nothing to load");
    page.write("example.com\tFALSE\t/\tTRUE\t4000000000\tsid\t1");
    page.click("cookies-load");
    // There is no browser on this computer, and the dialog says so.
    assert!(page.has_dialog());
    page.press("escape");
    assert!(!page.has_dialog());
}

#[gpui_kit::test]
fn cookies_are_saved_under_the_bar(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1).remove(0).id;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("shop.json");
    let save = |page: &mut Page| {
        page.window
            .update(|window, cx| cookies::run(cookies::Work::Save, id, window, cx));
    };
    save(&mut page);
    // The window of the system is open already.
    save(&mut page);
    page.window
        .simulate_new_path_selection(move |_| Some(file.clone()));
    assert!(!page.window.did_prompt_for_new_path());
    let is_at_work = |page: &mut Page| page.window.update(|_, cx| super::bar(cx).is_some());
    page.window.run_until_parked();
    assert!(is_at_work(&mut page));
    // There is no browser on this computer to read them with.
    page.is_done();
    assert!(!is_at_work(&mut page));
}

#[gpui_kit::test]
fn a_press_opens_one_window_of_the_system(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let ids = page.create("Shop", 1).iter().map(|card| card.id).collect();
    page.export(ids);
    page.click(BROWSER_DATA);
    page.click("export-go-on");
    page.click("export-go-on");
    page.window.simulate_new_path_selection(|_| None);
    assert!(!page.window.did_prompt_for_new_path());
    // The person has changed their mind about the place, and may press again.
    page.settle();
    page.click("export-go-on");
    assert!(page.window.did_prompt_for_new_path());
}

#[gpui_kit::test]
fn what_is_kept_is_chosen_in_the_settings(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.go_to(crate::ui::section::Section::Settings);
    page.window.update(|_, cx| show_part(Part::Storage, cx));
    page.settle();
    page.click("bin-days-3");
    let days = |page: &mut Page| {
        page.window
            .update(|_, cx| SettingsStore::db(cx).trash_retention_days)
    };
    assert_eq!(days(&mut page), None);
    page.click("bin-days-0");
    assert_eq!(days(&mut page), Some(7));
    assert_eq!(page.ask(BackupList {}), []);
    page.click("restore-copy");
    assert!(!page.has_dialog(), "there is no copy to choose from");
}

/// Nothing of it would stay, and nobody would tell of that afterwards.
#[gpui_kit::test]
fn the_end_of_the_program_is_asked_about_while_a_file_is_at_work(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let ids: Vec<_> = page.create("Shop", 2).iter().map(|card| card.id).collect();
    let mut asks = |is_at_work, states: &[SessionState]| {
        let sessions = ids.iter().zip(states).map(|(id, state)| Session {
            profile_id: *id,
            state: state.clone(),
            network: None,
            cut: None,
            new_address: None,
            route_id: None,
            hold: None,
        });
        page.window.update(|_, cx| {
            let ui = Ui::global(cx);
            let (profiles, transfer) = (ui.profiles.clone(), ui.transfer.clone());
            transfer.update(cx, |transfer, cx| transfer.pretend(is_at_work, cx));
            profiles.update(cx, |profiles, cx| {
                profiles.learn_sessions(sessions.collect(), cx);
            });
            let question = ends_with_the_program(cx);
            question.map(|question| (question.title.to_string(), question.text.to_string()))
        })
    };
    let title = "Остановить экспорт и выйти?";
    let states = [
        SessionState::Moving { done: 0, whole: 9 },
        SessionState::Running { since: 0 },
    ];
    assert_eq!(asks(false, &[]), None);
    // By an agent, and by the person.
    for is_at_work in [false, true] {
        let file = asks(is_at_work, &states[..1]).unwrap();
        assert_eq!(file, (title.to_owned(), "Файл не будет создан.".to_owned()));
    }
    let both = asks(true, &states).unwrap();
    assert!(
        both.0 == title
            && both
                .1
                .starts_with("Файл не будет создан. Браузеры закроются")
    );
    let browser = asks(false, &states[1..]).unwrap();
    assert_eq!(browser.0, "Закрыть 2\u{a0}открытых профиля и выйти?");
}
