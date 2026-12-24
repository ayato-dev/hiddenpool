//! Files with profiles and cookies as a person meets them.
#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use std::path::PathBuf;

use gpui_kit::TestAppContext;
use hp_domain::ProfileId;
use hp_domain::command::profiles::{ProfilePurge, ProfileTrash};
use hp_domain::command::upkeep::BackupList;

use crate::ui::settings_screen::{Part, show_part};
use crate::ui::settings_store::SettingsStore;
use crate::ui::testing::Page;
use crate::ui::{Ui, cookies};

const PASSWORD: &str = "seven quiet lamps under water";

impl Page {
    fn export(&mut self, ids: Vec<ProfileId>) {
        self.window
            .update(|window, cx| super::ask_to_export(ids, window, cx));
        self.settle();
        assert!(self.has_dialog());
    }

    /// The person chooses this place in the window of Windows.
    fn save_as(&mut self, path: &std::path::Path) {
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
    page.click("export-what-1");
    page.click("export-go-on");
    page.save_as(&file);
    assert!(file.exists() && !page.has_dialog());

    std::fs::write(&file, "something else").unwrap();
    page.open_file(file);
    assert!(page.has_dialog(), "the person hears what is wrong with it");
    page.click("import-cancel");
    assert!(!page.has_dialog());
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
