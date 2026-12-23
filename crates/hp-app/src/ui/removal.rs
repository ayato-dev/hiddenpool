//! The program leaves the Mac. Dragging it to the Trash would leave its data, its key and the
//! start with the Mac behind.

use gpui_kit::component::WindowExt;
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div, px,
};
use hp_platform::desktop::bundle_of;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog;
use hp_ui::components::setting_row::SettingRow;
use hp_ui::{Icon, TextRole, TextStyled as _, Tone, metrics};

use super::card::{cancel, words};
use super::settings_controls::button;
use super::{Ui, i18n};

/// `None` for a program that was built here and runs from its sources.
pub fn row(title: SharedString, cx: &App) -> Option<AnyElement> {
    bundle_of(&Ui::global(cx).env.exe)?;
    let start = button("removal", "settings.removal.start", cx, |window, cx| {
        if Ui::global(cx).profiles.read(cx).lists().open_count() > 0 {
            ask_to_close(window, cx);
        } else {
            ask(window, cx);
        }
    });
    let row = SettingRow::new(Icon::Bin, Tone::Rose, title).child(start);
    Some(row.into_any_element())
}

/// Browsers may outlive the program, and their data must not go while they work.
fn ask_to_close(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, cx| {
        let title = i18n::text("settings.removal.open", cx);
        let understood = Action::new(
            "removal-understood",
            i18n::text("settings.removal.understood", cx),
            ActionLook::Main,
            WindowExt::close_dialog,
        );
        dialog::titled(dialog, title, metrics::WINDOW, cx)
            .child(words(i18n::text("settings.removal.open_text", cx), cx))
            .child(dialog::foot().child(understood.wide()))
    });
}

pub fn ask(window: &mut Window, cx: &mut App) {
    let with_data: Entity<bool> = cx.new(|_| false);
    window.open_dialog(cx, move |dialog, _, cx| {
        let label = i18n::text("settings.removal.with_data", cx);
        let toggled = with_data.clone();
        let change = move |is_on: bool, window: &mut Window, cx: &mut App| {
            toggled.update(cx, |on, _| *on = is_on);
            window.refresh();
        };
        let tick = CheckRow::new(
            "removal-with-data",
            label.clone(),
            *with_data.read(cx),
            change,
        )
        .child(div().text_role(TextRole::Body).child(label));
        let chosen = with_data.clone();
        let yes = Action::new(
            "removal-yes",
            i18n::text("settings.removal.yes", cx),
            ActionLook::Quiet,
            move |window, cx| {
                window.close_dialog(cx);
                Ui::global(cx).core.remove(*chosen.read(cx));
            },
        );
        let title = i18n::text("settings.removal.question", cx);
        dialog::titled(dialog, title, metrics::WINDOW, cx)
            .child(words(i18n::text("settings.removal.text", cx), cx))
            .child(div().mx(px(-14.)).child(tick))
            .child(
                dialog::foot()
                    .child(cancel("removal-no", cx).wide())
                    .child(yes.wide()),
            )
    });
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use gpui_kit::TestAppContext;
    use hp_core::AfterQuit;

    use super::ask;
    use crate::ui::testing::Page;

    #[gpui_kit::test]
    fn the_data_go_only_when_that_is_ticked(cx: &mut TestAppContext) {
        for with_data in [false, true] {
            let mut page = Page::new(cx);
            page.window.update(ask);
            page.settle();
            if with_data {
                page.click("removal-with-data");
            }
            assert_eq!(page.shutdown.after(), None);
            page.click("removal-yes");
            assert_eq!(page.shutdown.after(), Some(AfterQuit::Remove { with_data }));
            assert!(page.shutdown.is_triggered());
        }
    }
}
