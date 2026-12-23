//! One of many: a list with a search, for what does not fit into a menu.

use std::rc::Rc;

use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::{Sizable as _, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use hp_ui::components::dialog;
use hp_ui::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

use super::i18n;

/// Something to choose.
#[derive(Debug, Clone)]
pub struct Offer {
    /// What the core calls it. It is found by this as well.
    pub value: String,
    pub label: SharedString,
}

/// Shows the offers in their order; `current` is marked.
pub fn open(
    placeholder: SharedString,
    offers: Vec<Offer>,
    current: Option<String>,
    on_choose: impl Fn(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let (offers, on_choose) = (Rc::new(offers), Rc::new(on_choose));
    let state = cx.new(|cx| CommandState::new(window, cx));
    let search = state.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let nothing = i18n::text("proxies.pick.nothing", cx);
        let (chosen_from, on_choose) = (Rc::clone(&offers), Rc::clone(&on_choose));
        let items = offers.iter().map(|offer| {
            let is_current = current.as_ref() == Some(&offer.value);
            let shown = offer.label.clone();
            CommandItem::new()
                .keywords([offer.value.clone()])
                .label(offer.label.clone())
                .child(move |_, _| {
                    let mark = is_current.then(|| Glyph::new(Icon::Check, metrics::ICON_SMALL));
                    div()
                        .flex()
                        .w_full()
                        .h(metrics::TILE)
                        .items_center()
                        .gap(px(12.))
                        .px(px(10.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_role(TextRole::Body)
                                .child(shown.clone()),
                        )
                        .children(mark)
                })
        });
        let command = Command::new(&state)
            .large()
            .bordered(false)
            .bg(tokens(cx).bg.island)
            .placeholder(placeholder.clone())
            .aria_label(placeholder.clone())
            .max_h(px(480.))
            .empty(move |_, _, _| nothing.clone())
            .on_confirm(move |chosen, window, cx| {
                window.close_dialog(cx);
                if let Some(offer) = chosen_from.get(chosen.row) {
                    on_choose(offer.value.clone(), window, cx);
                }
            });
        dialog::framed(dialog, metrics::WINDOW, cx)
            .child(command.group(CommandGroup::new().items(items)))
    });
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    search.update(cx, |search, cx| search.focus(window, cx));
}
