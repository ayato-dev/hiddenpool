//! Chooses a proxy for profiles (07 §3.16): from the saved ones, or a new one, pasted into the
//! same field or added by its fields.

use std::rc::Rc;

use gpui_kit::component::WindowExt;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem};
use gpui_kit::{
    AnyElement, App, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window, div,
};
use hp_domain::RouteId;
use hp_domain::command::routes::{LineResult, RouteCheck, RouteImport};
use hp_domain::route::{Line, Password, Protocol, Way, parse_list};
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::{Glyph, Icon, metrics, tokens};

use super::add::{self, Added};
use super::screen::picture;
use super::store::Cards;
use super::words;
use crate::locale::Locale;
use crate::ui::choose::{self, SearchList};
use crate::ui::core_link::send;
use crate::ui::{Ui, i18n};

/// Gets the chosen routes: one, or as many as were pasted.
pub type OnPick = Rc<dyn Fn(Vec<RouteId>, &mut Window, &mut App)>;

/// `current` is marked. The direct way is offered first.
pub fn open(
    current: Option<RouteId>,
    on_pick: impl Fn(Vec<RouteId>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    open_among(Offer::Everything, current, on_pick, window, cx);
}

/// Another proxy in the place of `broken`. Without one the profile would show this computer, and
/// nobody may get there by a press on `Enter`.
pub fn open_instead_of(
    broken: RouteId,
    on_pick: impl Fn(Vec<RouteId>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    open_among(Offer::Others, Some(broken), on_pick, window, cx);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// "Without a proxy" and every saved one.
    Everything,
    /// The proxies that are not the current one.
    Others,
}

fn open_among(
    offer: Offer,
    current: Option<RouteId>,
    on_pick: impl Fn(Vec<RouteId>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let on_pick: OnPick = Rc::new(on_pick);
    let done: Callback = Rc::new(WindowExt::close_dialog);
    let list = ProxyList::new(offer, current, done, Rc::clone(&on_pick), window, cx);
    let list = Rc::new(list);
    let search = Rc::clone(&list);
    window.open_dialog(cx, move |dialog, window, cx| {
        let list = list.show(window, cx);
        let for_new = Rc::clone(&on_pick);
        let add = i18n::text("proxies.add", cx);
        let add = Action::new("pick-add", add, ActionLook::Quiet, move |window, cx| {
            window.close_dialog(cx);
            let on_pick = Rc::clone(&for_new);
            // One window cannot open while the other is still there.
            window.defer(cx, move |window, cx| {
                add_new(offer, current, on_pick, window, cx);
            });
        });
        dialog::framed(dialog, metrics::WINDOW, cx)
            .child(Contents::new().child(list).buttons([add.icon(Icon::Plus)]))
    });
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    search.focus(window, cx);
}

/// What the rows of the list are made of.
type MadeOf = (SharedString, Rc<Cards>, Locale);

/// The saved proxies with a search that takes new ones as well.
pub struct ProxyList {
    offer: Offer,
    current: Option<RouteId>,
    list: SearchList<MadeOf>,
    /// The person has answered. Proxies that are new have to be saved before `on_pick` hears of
    /// them.
    done: Callback,
    on_pick: OnPick,
}

impl ProxyList {
    pub fn new(
        offer: Offer,
        current: Option<RouteId>,
        done: Callback,
        on_pick: OnPick,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        Self {
            offer,
            current,
            list: SearchList::new(window, cx),
            done,
            on_pick,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.list.focus(window, cx);
    }

    pub fn show(&self, window: &Window, cx: &App) -> AnyElement {
        let text = self.list.query(cx);
        let proxies = Rc::clone(Ui::global(cx).proxies.read(cx).cards());
        let made_of = (text.clone(), proxies, i18n::locale(cx));
        let fill = |list: Command, cx: &App| {
            let answers = (Rc::clone(&self.done), Rc::clone(&self.on_pick));
            fill(list, &text, self.offer, self.current, answers, cx)
        };
        self.list.show(made_of, window, cx, fill)
    }
}

/// What `text` itself says comes first, then the saved ones.
fn fill(
    mut list: Command,
    text: &str,
    offer: Offer,
    current: Option<RouteId>,
    (done, on_pick): (Callback, OnPick),
    cx: &App,
) -> Command {
    let pasted = pasted(text);
    if let Some(pasted) = &pasted {
        let label = pasted.label(cx);
        let shown = label.clone();
        let item = CommandItem::new()
            .keywords([text.to_owned()])
            .label(label)
            .child(move |_, _| {
                let plus = Glyph::new(Icon::Plus, metrics::ICON_SMALL).into_any_element();
                choose::row(Some(plus), shown.clone(), None)
            });
        list = list.group(CommandGroup::new().items([item]));
    }
    let nothing = i18n::text("proxies.pick.nothing", cx);
    list.aria_label(i18n::text("proxies.pick.name", cx))
        .placeholder(i18n::text("proxies.pick.placeholder", cx))
        .empty(move |_, _, _| nothing.clone())
        .on_confirm(move |chosen, window, cx| {
            done(window, cx);
            let has_new = pasted.is_some();
            if let (0, Some(pasted)) = (chosen.section, &pasted) {
                add(pasted.list.clone(), Rc::clone(&on_pick), cx);
            } else if chosen.section == usize::from(has_new) {
                let id = offered(offer, current, cx).nth(chosen.row);
                if let Some(id) = id {
                    on_pick(vec![id], window, cx);
                }
            }
        })
        .group(CommandGroup::new().items(saved(offer, current, cx)))
}

/// The window for new ones over the one that asks for a proxy. What was added is chosen.
fn add_new(
    offer: Offer,
    current: Option<RouteId>,
    on_pick: OnPick,
    window: &mut Window,
    cx: &mut App,
) {
    let take = move |added: &Added, window: &mut Window, cx: &mut App| {
        let on_pick = Rc::clone(&on_pick);
        match added {
            Added::Proxies(new) => {
                let route_ids = new.clone();
                send(RouteCheck { route_ids }, cx, |_, _, _| {});
                on_pick(new.clone(), window, cx);
            }
            // It has many servers, and only the person knows which one is meant.
            Added::Subscription => window.defer(cx, move |window, cx| {
                let on_pick = move |ids, window: &mut Window, cx: &mut App| {
                    on_pick(ids, window, cx);
                };
                open_among(offer, current, on_pick, window, cx);
            }),
        }
    };
    add::open(take, window, cx);
}

/// What can be chosen, in the order of the page.
fn offered(offer: Offer, current: Option<RouteId>, cx: &App) -> impl Iterator<Item = RouteId> {
    let direct = (offer == Offer::Everything).then_some(RouteId::DIRECT);
    let cards = Ui::global(cx).proxies.read(cx).cards().iter();
    let ids = cards.map(|card| card.id);
    let ids = ids.filter(move |id| offer == Offer::Everything || Some(*id) != current);
    direct.into_iter().chain(ids)
}

fn saved(offer: Offer, current: Option<RouteId>, cx: &App) -> Vec<CommandItem> {
    let none = i18n::text("proxies.none", cx);
    let shown = none.clone();
    let is_current = current == Some(RouteId::DIRECT);
    let direct = CommandItem::new().label(none).child(move |_, _| {
        let door = Glyph::new(Icon::Door, metrics::ICON).into_any_element();
        choose::row(Some(door), shown.clone(), is_current.then(choose::mark))
    });
    let store = Ui::global(cx).proxies.read(cx);
    let proxies = offered(offer, current, cx).filter_map(|id| store.card(id));
    let proxies = proxies.map(|card| {
        let name = SharedString::from(card.name.to_string());
        let is_current = current == Some(card.id);
        let (card, shown) = (card.clone(), name.clone());
        CommandItem::new()
            .keywords([words::searched(&card, cx)])
            .label(name)
            .child(move |_, cx| {
                let trouble = card.last_check.as_ref().is_some_and(|last| !last.works());
                let note = if is_current {
                    choose::mark()
                } else if trouble {
                    div()
                        .text_color(tokens(cx).signal.fg)
                        .child(Glyph::new(Icon::Alert, metrics::ICON_SMALL))
                        .into_any_element()
                } else {
                    words::kind(&card, cx).into_any_element()
                };
                let sign = picture(&card, metrics::FLAG_SMALL);
                choose::row(Some(sign), shown.clone(), Some(note))
            })
    });
    let direct = (offer == Offer::Everything).then_some(direct);
    direct.into_iter().chain(proxies).collect()
}

/// Proxies found in the text of the search.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pasted {
    /// One a line.
    list: String,
    count: usize,
    first: String,
}

impl Pasted {
    fn label(&self, cx: &App) -> SharedString {
        if self.count == 1 {
            i18n::text_with("proxies.pick.add", "address", &self.first, cx)
        } else {
            i18n::text_counted("proxies.pick.add_many", self.count, cx)
        }
    }
}

/// The field turns the ends of pasted lines into spaces, and no proxy has a space inside.
fn pasted(text: &str) -> Option<Pasted> {
    let list = text.split_whitespace().collect::<Vec<_>>().join("\n");
    let mut addresses = parse_list(&list, &Protocol::Unknown).filter_map(|(_, line)| match line {
        Line::Proxy(listed) => Some(listed.proxy.address()),
        Line::Other(listed) => match listed.way {
            Way::Xray(server) => Some(server.address()),
            _ => None,
        },
        Line::Unclear { address_first, .. } => Some(address_first.proxy.address()),
        Line::Bad(_) => None,
    });
    let first = addresses.next()?;
    let count = 1 + addresses.count();
    Some(Pasted { list, count, first })
}

/// Saves the pasted proxies and gives them out in the order of the lines. Those that were
/// saved before are taken as they are.
fn add(list: String, on_pick: OnPick, cx: &mut App) {
    let request = RouteImport {
        text: Password::new(list),
        protocol: None,
        name_prefix: None,
        unclear: Some(hp_domain::command::routes::Reading::AddressFirst),
        dry_run: false,
    };
    send(request, cx, move |done, window, cx| {
        let mut new = Vec::new();
        let mut all = Vec::new();
        for line in done.lines {
            match line.result {
                LineResult::New {
                    route_id: Some(id), ..
                } => {
                    new.push(id);
                    all.push(id);
                }
                LineResult::Known { route_id, .. } => all.push(route_id),
                _ => {}
            }
        }
        send(RouteCheck { route_ids: new }, cx, |_, _, _| {});
        if !all.is_empty() {
            on_pick(all, window, cx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxies_are_found_in_a_pasted_text() {
        assert_eq!(pasted("Берлин"), None);
        assert_eq!(pasted("de 2"), None);
        let one = pasted(" socks5://a:b@1.1.1.1:1080 ").unwrap();
        assert_eq!((one.count, one.first.as_str()), (1, "1.1.1.1:1080"));
        let many = pasted("1.1.1.1:80:a:b rubbish 2.2.2.2:80:a:b 3.3.3.3:90").unwrap();
        assert_eq!((many.count, many.list.lines().count()), (3, 4));
    }
}
