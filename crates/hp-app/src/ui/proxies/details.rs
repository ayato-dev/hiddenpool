//! The window about one proxy (07 §4.3, §4.4). Every field is saved when the person leaves it.

use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Task, Window, div,
};
use hp_domain::RouteId;
use hp_domain::command::routes::{RouteCheck, RouteUpdate};
use hp_domain::error::CommandError;
use hp_domain::profile::RouteName;
use hp_domain::route::tor::{Bridges, Tor};
use hp_domain::route::tunnel::Tunnel;
use hp_domain::route::xray::{Cover, Server};
use hp_domain::route::{
    CheckReport, Exit, Line, LineProblem, ListedProxy, Password, PasswordState, Protocol, Proxy,
    RouteCard, Way, parse_line,
};
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::{FormGroup, FormRow, TextArea, TextField, Value};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::menu::{Entries, MenuButton};
use hp_ui::{Icon, metrics};

use super::entries::{self, PROTOCOLS, same_kind};
use super::screen::picture;
use super::store::{Changed, ProxiesStore};
use super::words;
use crate::ui::card;
use crate::ui::core_link::send;
use crate::ui::format;
use crate::ui::profiles::{broken, chosen, explain_text};
use crate::ui::written::{SavesFields, Written};
use crate::ui::{Ui, i18n};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Address,
    Port,
    Login,
    Password,
    Bridges,
    /// Whatever is chosen from lists and not written.
    Choice,
}

/// What the person has changed: gets the proxy as the changes before this one have left it. `None`:
/// it says so already.
pub type Edit = Box<dyn FnOnce(&RouteCard) -> Option<RouteUpdate>>;

fn nothing(card: &RouteCard) -> RouteUpdate {
    RouteUpdate {
        route_id: card.id,
        name: None,
        way: None,
        password: None,
        ignores_new_address: None,
    }
}

fn to_way(way: Way) -> Edit {
    Box::new(move |card| {
        (way != card.way).then(|| RouteUpdate {
            way: Some(way),
            ..nothing(card)
        })
    })
}

fn of_proxy(change: impl FnOnce(&mut Proxy) + 'static) -> Edit {
    Box::new(move |card| {
        let Way::Proxy(proxy) = &card.way else {
            return None;
        };
        let mut proxy = proxy.clone();
        change(&mut proxy);
        to_way(Way::Proxy(proxy))(card)
    })
}

/// The proxy of a pasted line. An address alone says nothing of the kind and of the login, and
/// they stay.
fn of_listed(listed: ListedProxy) -> Edit {
    let ListedProxy {
        proxy: told,
        password,
        ..
    } = listed;
    let is_link = told.protocol != Protocol::Unknown;
    let names_user = is_link || !told.login.is_empty() || !password.is_empty();
    let moved = of_proxy(move |proxy| {
        proxy.host = told.host;
        proxy.port = told.port;
        if is_link {
            proxy.protocol = told.protocol;
        }
        if names_user {
            proxy.login = told.login;
        }
    });
    if !names_user {
        return moved;
    }
    // Otherwise the new server would hear the password of the old one.
    Box::new(move |card| {
        Some(RouteUpdate {
            password: Some(password),
            ..moved(card).unwrap_or_else(|| nothing(card))
        })
    })
}

fn of_tor(change: impl FnOnce(&mut Tor) + 'static) -> Edit {
    Box::new(move |card| {
        let Way::Tor(tor) = &card.way else {
            return None;
        };
        let mut tor = tor.clone();
        change(&mut tor);
        to_way(Way::Tor(tor))(card)
    })
}

pub struct Details {
    id: RouteId,
    store: Entity<ProxiesStore>,
    name: Entity<InputState>,
    address: Entity<InputState>,
    port: Entity<InputState>,
    login: Entity<InputState>,
    password: Entity<InputState>,
    bridges: Entity<TextareaState>,
    written: Written<Field>,
    /// The person is about to give bridges of their own.
    has_own_bridges: bool,
    menu: Entries,
    close: Callback,
    _subscriptions: Vec<Subscription>,
}

impl SavesFields for Details {
    type Field = Field;
    type Change = Edit;

    fn written(&mut self) -> &mut Written<Field> {
        &mut self.written
    }

    fn is_there(&self, cx: &App) -> bool {
        self.card(cx).is_some()
    }

    fn change_of(&self, field: Field, cx: &App) -> Result<Edit, SharedString> {
        let text = self.written.value(field, cx);
        let line = |problem: &LineProblem| words::line_problem(problem, cx);
        Ok(match field {
            Field::Name => {
                let name = RouteName::new(&text)
                    .map_err(|problem| explain_text(problem, "profiles.name_empty", cx))?;
                Box::new(move |card| {
                    (name != card.name).then(|| RouteUpdate {
                        name: Some(name),
                        ..nothing(card)
                    })
                })
            }
            Field::Address => {
                let text = text.trim();
                match (text.parse(), parse_line(text, &Protocol::Unknown)) {
                    (Ok(host), _) => of_proxy(move |proxy| proxy.host = host),
                    // The whole proxy may be pasted here as well.
                    (_, Line::Proxy(listed)) => of_listed(listed),
                    (_, Line::Bad(problem)) => return Err(line(&problem)),
                    _ => return Err(line(&LineProblem::Form)),
                }
            }
            Field::Port => {
                let text = text.trim().to_owned();
                let port = text.parse();
                let port = port.map_err(|_| line(&LineProblem::Port { text }))?;
                of_proxy(move |proxy| proxy.port = port)
            }
            Field::Login => {
                let login = text.trim().to_owned();
                of_proxy(move |proxy| proxy.login = login)
            }
            // The secret of Tor are its bridges.
            Field::Password | Field::Bridges => {
                let secret = Password::new(text.to_string());
                let to_own = of_tor(|tor| tor.bridges = Bridges::Own);
                Box::new(move |card| {
                    Some(RouteUpdate {
                        password: Some(secret),
                        ..to_own(card).unwrap_or_else(|| nothing(card))
                    })
                })
            }
            Field::Choice => Box::new(|_| None),
        })
    }

    fn change(&self, edit: Edit, cx: &mut App) -> Task<Result<(), CommandError>> {
        let (id, store) = (self.id, self.store.clone());
        store.update(cx, |store, cx| store.edit(id, edit, cx))
    }
}

impl Details {
    pub fn new(
        id: RouteId,
        menu: Entries,
        close: Callback,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = Ui::global(cx).proxies.clone();
        let plain =
            |window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx));
        let (name, address) = (plain(window, cx), plain(window, cx));
        let (port, login) = (plain(window, cx), plain(window, cx));
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let bridges = cx.new(|cx| TextArea::state(3, 10, window, cx));
        let mut subscriptions = vec![
            cx.subscribe_in(&store, window, |this, _, _: &Changed, window, cx| {
                this.fill(window, cx);
            }),
            // The last check of it.
            cx.observe(&store, |_, _, cx| cx.notify()),
        ];
        let lines = [
            (Field::Name, &name),
            (Field::Address, &address),
            (Field::Port, &port),
            (Field::Login, &login),
            (Field::Password, &password),
        ];
        let fields = lines.map(|(field, input)| (field, input.clone().into()));
        let tall = (Field::Bridges, bridges.clone().into());
        let written = Written::new(fields.into_iter().chain([tall]));
        for (field, input) in lines {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                move |this, _, event: &InputEvent, window, cx| {
                    this.on_input(field, event, window, cx);
                },
            ));
        }
        subscriptions.push(cx.subscribe_in(
            &bridges,
            window,
            |this, _, event: &InputEvent, window, cx| {
                // A new line is no end of the list.
                if !matches!(event, InputEvent::PressEnter { .. }) {
                    this.on_input(Field::Bridges, event, window, cx);
                }
            },
        ));
        subscriptions.extend(Self::save_at_the_end(cx));
        let mut details = Self {
            id,
            store,
            name,
            address,
            port,
            login,
            password,
            bridges,
            written,
            has_own_bridges: false,
            menu,
            close,
            _subscriptions: subscriptions,
        };
        details.fill(window, cx);
        details
    }

    pub fn id(&self) -> RouteId {
        self.id
    }

    fn card<'a>(&self, cx: &'a App) -> Option<&'a RouteCard> {
        self.store.read(cx).card(self.id)
    }

    /// Shows what the core has, except where the person has written something else. Of a password
    /// and of bridges it tells only that they are there: nobody needs to see how long they are.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card(cx) else { return };
        let (address, port, login) = match &card.way {
            Way::Proxy(proxy) => (
                proxy.host.to_string(),
                proxy.port.to_string(),
                proxy.login.clone(),
            ),
            _ => Default::default(),
        };
        let kept = match card.password {
            PasswordState::Set => "proxies.password_kept",
            PasswordState::Lost => "proxies.password_lost",
            PasswordState::None => "proxies.password_none",
        };
        let has_bridges = card.password == PasswordState::Set;
        let (name, kept) = (card.name.to_string(), i18n::text(kept, cx));
        for (field, text) in [
            (Field::Name, name),
            (Field::Address, address),
            (Field::Port, port),
            (Field::Login, login),
        ] {
            self.written.follow(field, text, window, cx);
        }
        let bridges = has_bridges.then(|| i18n::text("proxies.tor.kept", cx));
        self.bridges.update(cx, |input, cx| {
            input.set_placeholder(bridges.unwrap_or_default(), window, cx);
        });
        self.password
            .update(cx, |input, cx| input.set_placeholder(kept, window, cx));
        cx.notify();
    }

    fn choose(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        self.written.forgive(Field::Choice);
        self.send(Field::Choice, edit, window, cx);
    }

    fn head(&self, card: &RouteCard, cx: &App) -> impl IntoElement {
        let checking = self.store.read(cx).is_checking(self.id);
        let state = match &card.last_check {
            _ if checking => i18n::text("proxies.checking", cx),
            Some(last) => i18n::text_with(
                "proxies.checked",
                "at",
                &format::moment(last.checked_at, cx),
                cx,
            ),
            None => i18n::text("proxies.never_checked", cx),
        };
        let name = TextField::new(&self.name, i18n::text("profiles.name", cx));
        card::subject_field(picture(card, metrics::FLAG_LARGE), name, state, cx)
    }

    /// The fields of a single proxy.
    fn proxy_rows(&self, proxy: &Proxy, cx: &mut Context<Self>) -> Vec<FormRow> {
        let this = cx.entity();
        let kind = words::protocol(&proxy.protocol, cx);
        let mut offered = PROTOCOLS.to_vec();
        // The kind in use keeps its details.
        if let Some(same) = offered
            .iter_mut()
            .find(|other| same_kind(other, &proxy.protocol))
        {
            *same = proxy.protocol.clone();
        }
        let choose = {
            let this = this.clone();
            move |protocol: Protocol, window: &mut Window, cx: &mut App| {
                let edit = of_proxy(move |proxy| proxy.protocol = protocol);
                this.update(cx, |this, cx| this.choose(edit, window, cx));
            }
        };
        let kinds = MenuButton::new(
            "proxy-kind",
            i18n::text_with("proxies.kind_is", "name", &kind, cx),
            chosen(kind, None),
            entries::protocols(proxy.protocol.clone(), offered, choose),
        );
        let field = |key: &str, field: Field, input: &Entity<InputState>, cx: &App| {
            let name = i18n::text(key, cx);
            FormRow::new(name.clone(), TextField::new(input, name))
                .problem(self.written.problem(field))
        };
        let mut rows = vec![
            field("proxies.address", Field::Address, &self.address, cx),
            field("proxies.slot.port", Field::Port, &self.port, cx),
            FormRow::new(i18n::text("proxies.kind", cx), kinds),
        ];
        if let Protocol::Shadowsocks { cipher } = proxy.protocol {
            let this = this.clone();
            let ciphers = entries::ciphers(cipher, move |cipher, window, cx| {
                let edit = of_proxy(move |proxy| {
                    proxy.protocol = Protocol::Shadowsocks { cipher };
                });
                this.update(cx, |this, cx| this.choose(edit, window, cx));
            });
            let name = i18n::text("proxies.cipher", cx);
            let button = MenuButton::new(
                "proxy-cipher",
                name.clone(),
                chosen(cipher.name().into(), None),
                ciphers,
            );
            rows.push(FormRow::new(name, button));
        } else {
            rows.push(field("proxies.login", Field::Login, &self.login, cx));
        }
        if proxy.protocol != Protocol::Socks4 {
            rows.push(field(
                "proxies.password",
                Field::Password,
                &self.password,
                cx,
            ));
        }
        if let Protocol::Https {
            insecure,
            server_name,
        } = &proxy.protocol
        {
            let answers = [
                (false, "proxies.certificate.check"),
                (true, "proxies.certificate.any"),
            ];
            let answers = answers.map(|(insecure_wanted, label)| {
                let this = this.clone();
                let protocol = Protocol::Https {
                    server_name: server_name.clone(),
                    insecure: insecure_wanted,
                };
                let label = i18n::text(label, cx);
                Choice::new(label, *insecure == insecure_wanted, move |window, cx| {
                    let protocol = protocol.clone();
                    let edit = of_proxy(move |proxy| proxy.protocol = protocol);
                    this.update(cx, |this, cx| this.choose(edit, window, cx));
                })
            });
            let name = i18n::text("proxies.certificate.title", cx);
            let choices = Choices::new("proxy-certificate", name.clone(), answers);
            rows.push(FormRow::new(name, choices));
        }
        rows
    }

    /// The proxies of a chain in the order the traffic goes.
    fn chain_rows(hops: &[RouteId], cx: &mut Context<Self>) -> Vec<FormRow> {
        let this = cx.entity();
        let row = |ix: usize, id: RouteId| {
            let mut swapped = hops.to_vec();
            let up = ix > 0;
            if up {
                swapped.swap(ix - 1, ix);
            }
            let this = this.clone();
            let number = i18n::text_with("proxies.hop", "number", &(ix + 1).to_string(), cx);
            let earlier = IconButton::new(
                SharedString::from(format!("hop-up-{ix}")),
                Icon::Up,
                i18n::text("proxies.hop_up", cx),
                move |window, cx| {
                    let edit = to_way(Way::Chain {
                        hops: swapped.clone(),
                    });
                    this.update(cx, |this, cx| this.choose(edit, window, cx));
                },
            )
            .small()
            .enabled(up);
            FormRow::new(number, Value::new(words::name(id, cx))).end(earlier)
        };
        hops.iter()
            .enumerate()
            .map(|(ix, id)| row(ix, *id))
            .collect()
    }

    /// A tunnel is what its file says: to change it, take another file.
    fn tunnel_rows(tunnel: &Tunnel, cx: &App) -> Vec<FormRow> {
        let row = |key: &str, value: String| told(key, value, cx);
        let joined = |values: Vec<String>| values.join(", ");
        let own = tunnel.addresses.iter().map(ToString::to_string).collect();
        let mut rows = vec![
            row("proxies.vpn.server", words::servers(tunnel)),
            row("proxies.vpn.own", joined(own)),
        ];
        if !tunnel.dns.is_empty() {
            let dns = tunnel.dns.iter().map(ToString::to_string).collect();
            rows.push(row("proxies.vpn.dns", joined(dns)));
        }
        rows
    }

    /// Where to come out of Tor, and how to come in.
    fn tor_rows(&self, tor: &Tor, cx: &mut Context<Self>) -> Vec<FormRow> {
        let this = cx.entity();
        let countries = {
            let this = this.clone();
            entries::countries(tor.country.clone(), move |country, window, cx| {
                let edit = of_tor(move |tor| tor.country = country);
                this.update(cx, |this, cx| this.choose(edit, window, cx));
            })
        };
        let is_own = self.has_own_bridges || tor.bridges == Bridges::Own;
        let current = if is_own { Bridges::Own } else { tor.bridges };
        let bridges = entries::bridges(current, move |bridges, window, cx| {
            this.update(cx, |this, cx| {
                this.has_own_bridges = bridges == Bridges::Own;
                cx.notify();
                // Bridges of their own are saved together with the first of them.
                if !this.has_own_bridges {
                    let edit = of_tor(move |tor| tor.bridges = bridges);
                    this.choose(edit, window, cx);
                }
            });
        });
        let menu = |id: &'static str, key: &str, value: SharedString, entries| {
            let name = i18n::text(key, cx);
            let button = MenuButton::new(id, name.clone(), chosen(value, None), entries);
            FormRow::new(name, button)
        };
        let mut rows = vec![
            menu(
                "tor-country",
                "proxies.tor.country",
                words::tor_country(tor, cx),
                countries,
            ),
            menu(
                "tor-bridges",
                "proxies.tor.bridges",
                words::bridges(current, cx),
                bridges,
            ),
        ];
        if is_own {
            let name = i18n::text("proxies.tor.own_lines", cx);
            let row = FormRow::new(name.clone(), TextArea::new(&self.bridges, name));
            let problem = self.written.problem(Field::Bridges);
            rows.push(row.stacked().problem(problem));
        }
        rows
    }

    /// The same with a server of Xray and its link.
    fn server_rows(server: &Server, cx: &App) -> Vec<FormRow> {
        let looks_like = match &server.cover {
            Cover::Tls { name, .. } | Cover::Reality { name, .. } => name.as_str(),
            Cover::None => "",
        };
        let mut rows = vec![told("proxies.vpn.server", server.address(), cx)];
        if !looks_like.is_empty() && looks_like != server.host.to_string() {
            rows.push(told("proxies.vpn.looks_like", looks_like.to_owned(), cx));
        }
        rows
    }

    /// Whether the person hears of its new addresses. `None`: it shows another one all the time.
    fn new_address(card: &RouteCard, cx: &mut Context<Self>) -> Option<FormGroup> {
        let exit = card.last_check.as_ref().map(|last| &last.exit);
        let is_changing = matches!(exit, Some(Exit::Changing { .. }));
        let ignores = card.ignores_new_address;
        if !ignores && (is_changing || matches!(card.way, Way::Tor(_))) {
            return None;
        }
        let this = cx.entity();
        let choose = move |ignores, window: &mut Window, cx: &mut App| {
            let edit: Edit = Box::new(move |card| {
                (ignores != card.ignores_new_address).then(|| RouteUpdate {
                    ignores_new_address: Some(ignores),
                    ..nothing(card)
                })
            });
            this.update(cx, |this, cx| this.choose(edit, window, cx));
        };
        let row = broken::setting("proxy-new-address", ignores, cx, choose);
        Some(FormGroup::new([row]))
    }

    /// What the last check has found out.
    fn exit_rows(report: &CheckReport, cx: &App) -> Vec<FormRow> {
        let row = |key: &str, value: Option<SharedString>| {
            let value = value?;
            Some(FormRow::told(i18n::text(key, cx), value))
        };
        let place = report.place.as_ref();
        let latency = report
            .latency_ms
            .map(|latency| words::milliseconds(latency, cx));
        let works = report.works();
        let rows = [
            row("proxies.exit", words::exit(report, cx)),
            row("proxies.ipv6", report.ipv6.map(|ip| ip.to_string().into())),
            row("proxies.place", place.map(|place| words::place(place, cx))),
            row(
                "proxies.time_zone",
                place.and_then(|place| place.time_zone.clone().map(Into::into)),
            ),
            row(
                "proxies.network",
                place.and_then(|place| place.network.clone().map(Into::into)),
            ),
            row("proxies.speed", latency),
            row(
                "proxies.udp.title",
                works.then(|| words::datagrams(report.datagrams, cx)),
            ),
        ];
        rows.into_iter().flatten().collect()
    }
}

/// A row nobody can change.
fn told(key: &str, value: String, cx: &App) -> FormRow {
    FormRow::told(i18n::text(key, cx), value)
}

impl Render for Details {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The proxy may have been deleted while its window was open.
        let Some(card) = self.card(cx).cloned() else {
            return div().into_any_element();
        };
        let checking = self.store.read(cx).is_checking(self.id);
        let trouble = card.last_check.as_ref().filter(|_| !checking);
        let trouble = trouble.and_then(|last| words::trouble(last, &card.way, cx));
        let program = self.store.read(cx).missing_program(&card);
        let program = program.and_then(|program| words::program(program, cx));
        let (coming, trouble) = match program {
            Some((text, false)) => (Some(text), None),
            Some((text, true)) => (None, Some(text)),
            None => (None, trouble),
        };
        let gone = card.is_gone.then(|| i18n::text("proxies.subs.is_gone", cx));
        let from = card.subscription.and_then(|id| {
            let mut all = self.store.read(cx).subscriptions().iter();
            let name = all.find(|known| known.id == id)?.name.to_string();
            Some(told("proxies.subs.one", name, cx))
        });
        let refused = [Field::Name, Field::Choice].map(|field| self.written.problem(field));
        let alerts = [trouble, gone].into_iter().chain(refused).flatten();
        let alerts: Vec<_> = alerts.map(|text| card::alert(text, cx)).collect();
        let rows = match &card.way {
            Way::Proxy(proxy) => self.proxy_rows(proxy, cx),
            Way::Chain { hops } => Self::chain_rows(hops, cx),
            Way::Tunnel(tunnel) => Self::tunnel_rows(tunnel, cx),
            Way::Xray(server) => Self::server_rows(server, cx),
            Way::Tor(tor) => self.tor_rows(tor, cx),
            Way::Direct => Vec::new(),
        };
        let exit = card
            .last_check
            .as_ref()
            .and_then(|last| FormGroup::some(Self::exit_rows(last, cx)));
        // What is known of it stands with what it is.
        let rows = FormGroup::some(rows.into_iter().chain(from));
        let id = self.id;
        let label = i18n::text("proxies.check", cx);
        let check = Action::new("check-proxy", label, ActionLook::Main, move |_, cx| {
            let route_ids = vec![id];
            send(RouteCheck { route_ids }, cx, |_, _, _| {});
        });
        let more = MenuButton::icon(
            "proxy-more",
            i18n::text("card.more", cx),
            Icon::More,
            Rc::clone(&self.menu),
        );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(card::head(self.head(&card, cx), Rc::clone(&self.close), cx))
            .child(
                card::body("proxy-details")
                    .children(coming.map(|text| card::note(text, cx)))
                    .children(alerts)
                    .children(rows)
                    .children(Self::new_address(&card, cx))
                    .children(exit),
            )
            .child(
                card::foot(cx)
                    .child(more)
                    .child(check.wide().busy(checking)),
            )
            .into_any_element()
    }
}
