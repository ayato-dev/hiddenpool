//! The list of keyboard shortcuts (07 §9).

use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, Window, div};
use hp_ui::components::dialog;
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
        let rows: Vec<_> = here.map(|shortcut| row(shortcut, cx)).collect();
        dialog::titled(
            dialog,
            i18n::text("shortcuts.title", cx),
            metrics::DIALOG,
            cx,
        )
        .children(rows)
    });
}

fn row(shortcut: &Shortcut, cx: &App) -> impl IntoElement {
    let t = tokens(cx);
    div()
        .flex()
        .items_center()
        .justify_between()
        .h(gpui_kit::px(42.))
        .px(metrics::CELL)
        .border_t_1()
        .border_color(t.line.cell)
        .child(
            div()
                .text_role(TextRole::Body)
                .text_color(t.text.primary)
                .child(i18n::text(shortcut.name, cx)),
        )
        .child(
            div()
                .text_role(TextRole::Caption)
                .text_color(t.text.secondary)
                .child(shortcut.label()),
        )
}
