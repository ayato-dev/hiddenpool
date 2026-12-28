//! The list of keyboard shortcuts (07 §9).

use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, Window, div, px};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::spoken;
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::actions::{SHORTCUTS, Shortcut};
use super::{Ui, i18n};

pub fn show(window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    window.open_dialog(cx, |dialog, _, cx| {
        let section = *Ui::global(cx).section.read(cx);
        let here = SHORTCUTS
            .iter()
            .filter(|shortcut| shortcut.works_in(section));
        let rows = dialog::lines()
            .gap_0()
            .children(here.map(|shortcut| row(shortcut, cx)));
        let title = i18n::text("shortcuts.title", cx);
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(Contents::new().child(rows))
    });
}

fn row(shortcut: &Shortcut, cx: &App) -> impl IntoElement {
    let t = tokens(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .h(px(42.))
        .child(
            div()
                .text_role(TextRole::Body)
                .child(spoken(i18n::text(shortcut.name, cx))),
        )
        .child(
            div()
                .px(px(10.))
                .py(px(4.))
                .rounded(metrics::RADIUS_SMALL)
                .bg(t.bg.field)
                .text_role(TextRole::Caption)
                .text_color(t.text.secondary)
                .child(spoken(shortcut.label())),
        )
}
