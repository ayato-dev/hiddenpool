//! One of many: a list with a search, for what does not fit into a menu.

use std::rc::Rc;

use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::{Sizable as _, WindowExt as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Div, Entity, Hsla, IntoElement as _, ParentElement as _,
    Pixels, SharedString, Styled as _, Window, div, px,
};
use hp_ui::components::{dialog, dot};
use hp_ui::{Glyph, Icon, Picture, Portrait, TextRole, TextStyled as _, metrics, tokens};

use super::i18n;

/// Something to choose.
#[derive(Debug, Clone)]
pub struct Offer {
    /// What the core calls it. It is found by this as well.
    pub value: String,
    pub label: SharedString,
    pub sign: Option<Sign>,
}

/// What stands before an offer.
#[derive(Debug, Clone, Copy)]
pub enum Sign {
    Icon(Icon),
    /// The colour of a group.
    Color(Hsla),
    /// The picture of a profile.
    Portrait(Picture),
}

impl Sign {
    fn show(self, cx: &App) -> AnyElement {
        match self {
            Self::Icon(icon) => div()
                .text_color(tokens(cx).text.tertiary)
                .child(Glyph::new(icon, metrics::ICON))
                .into_any_element(),
            Self::Color(color) => dot(color).into_any_element(),
            Self::Portrait(picture) => {
                Portrait::new(picture, metrics::PICTURE_SMALL).into_any_element()
            }
        }
    }
}

/// What gpui-kit leaves between the rows of a list and its edges.
const KIT_SPACE: Pixels = px(4.);

/// A list with a search over the whole width of a window. `name` is what a screen reader calls
/// it.
pub fn command(
    state: &Entity<CommandState>,
    name: SharedString,
    placeholder: SharedString,
    nothing: SharedString,
    cx: &App,
) -> Command {
    Command::new(state)
        .large()
        .bordered(false)
        .bg(tokens(cx).bg.island)
        .placeholder(placeholder)
        .aria_label(name)
        .max_h(px(480.))
        .empty(move |_, _, _| nothing.clone())
        // The rows end where the window ends for everything else in it.
        .w_auto()
        .mx(-KIT_SPACE)
        .mb(-KIT_SPACE)
        .rounded(metrics::RADIUS + KIT_SPACE)
}

/// A row of such a list: a picture, words and, at the end, a few more or a mark.
pub fn row(sign: Option<AnyElement>, name: SharedString, note: Option<AnyElement>) -> Div {
    let sign = sign.map(|sign| {
        div()
            .flex()
            .flex_none()
            .w(metrics::TILE_SMALL)
            .justify_center()
            .child(sign)
    });
    let note = note.map(|note| {
        div()
            .flex_none()
            .pr(px(6.))
            .text_role(TextRole::Caption)
            .child(note)
    });
    div()
        .flex()
        .w_full()
        .h(metrics::CONTROL_SMALL)
        .items_center()
        .gap(px(12.))
        .children(sign)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_role(TextRole::Body)
                .child(name),
        )
        .children(note)
}

/// Marks what is chosen now.
pub fn mark() -> AnyElement {
    Glyph::new(Icon::Check, metrics::ICON_SMALL).into_any_element()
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
            let (shown, sign) = (offer.label.clone(), offer.sign);
            CommandItem::new()
                .keywords([offer.value.clone()])
                .label(offer.label.clone())
                .child(move |_, cx| {
                    let sign = sign.map(|sign| sign.show(cx));
                    row(sign, shown.clone(), is_current.then(mark))
                })
        });
        let (name, placeholder) = (placeholder.clone(), placeholder.clone());
        let command = command(&state, name, placeholder, nothing, cx).on_confirm(
            move |chosen, window, cx| {
                window.close_dialog(cx);
                if let Some(offer) = chosen_from.get(chosen.row) {
                    on_choose(offer.value.clone(), window, cx);
                }
            },
        );
        dialog::framed(dialog, metrics::WINDOW, cx)
            .child(command.group(CommandGroup::new().items(items)))
    });
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    search.update(cx, |search, cx| search.focus(window, cx));
}
