//! The panel about one proxy (07 §4.3, §4.4). Every field is saved when the person leaves it.

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px,
};
use hp_domain::RouteId;
use hp_domain::command::routes::{RouteCheck, RouteUpdate};
use hp_domain::profile::RouteName;
use hp_domain::route::tor::{Bridges, Tor};
use hp_domain::route::tunnel::Tunnel;
use hp_domain::route::xray::{Cover, Server};
use hp_domain::route::{
    CheckReport, Line, LineProblem, Password, PasswordState, Protocol, Proxy, RouteCard, Way,
    parse_line,
};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::{FormRow, TextArea, TextField, Value};
use hp_ui::components::icon_cell::IconCell;
use hp_ui::components::menu::MenuCell;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::entries::{self, PROTOCOLS, same_kind};
use super::screen::picture;
use super::store::{Changed, ProxiesStore};
use super::words;
use crate::ui::core_link::send;
use crate::ui::format;
use crate::ui::profiles::{chosen, explain_text};
use crate::ui::{Ui, i18n, window};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Address,
    Login,
    Password,
    Bridges,
}

pub struct Details {
    id: RouteId,
    store: Entity<ProxiesStore>,
    name: Entity<InputState>,
    address: Entity<InputState>,
    login: Entity<InputState>,
    password: Entity<InputState>,
    bridges: Entity<TextareaState>,
    /// The person is about to give bridges of their own.
    has_own_bridges: bool,
    /// Why a field was not saved.
    problem: Option<(Field, SharedString)>,
    _subscriptions: Vec<Subscription>,
}

impl Details {
    pub fn new(id: RouteId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).proxies.clone();
        let plain =
            |window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx));
        let (name, address, login) = (plain(window, cx), plain(window, cx), plain(window, cx));
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let bridges = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 10));
        let mut subscriptions =
            vec![
                cx.subscribe_in(&store, window, |this, _, _: &Changed, window, cx| {
                    this.fill(window, cx);
                }),
            ];
        for (field, input) in [
            (Field::Name, &name),
            (Field::Address, &address),
            (Field::Login, &login),
            (Field::Password, &password),
        ] {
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
        subscriptions.push(cx.on_release(Self::save_the_rest));
        let mut details = Self {
            id,
            store,
            name,
            address,
            login,
            password,
            bridges,
            has_own_bridges: false,
            problem: None,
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

    /// Shows what the core has, except in a field the person is typing in.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card(cx) else { return };
        let (address, login) = match &card.way {
            Way::Proxy(proxy) => (proxy.address(), proxy.login.clone()),
            _ => Default::default(),
        };
        let kept = match card.password {
            PasswordState::Set => "proxies.password_kept",
            PasswordState::Lost => "proxies.password_lost",
            PasswordState::None => "proxies.password_none",
        };
        let has_bridges = card.password == PasswordState::Set;
        let (name, kept) = (card.name.to_string(), i18n::text(kept, cx));
        for (input, text) in [
            (&self.name, name),
            (&self.address, address),
            (&self.login, login),
        ] {
            input.update(cx, |input, cx| {
                if !input.focus_handle(cx).is_focused(window) && *input.value() != *text {
                    input.set_value(text, window, cx);
                }
            });
        }
        let bridges = has_bridges.then(|| i18n::text("proxies.tor.kept", cx));
        self.bridges.update(cx, |input, cx| {
            input.set_placeholder(bridges.unwrap_or_default(), window, cx);
        });
        self.password
            .update(cx, |input, cx| input.set_placeholder(kept, window, cx));
        cx.notify();
    }

    fn on_input(
        &mut self,
        field: Field,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Blur | InputEvent::PressEnter { .. } => self.save(field, window, cx),
            InputEvent::Change => {
                // What is being corrected needs no blame.
                if self.problem.as_ref().is_some_and(|(at, _)| *at == field) {
                    self.problem = None;
                    cx.notify();
                }
            }
            InputEvent::Focus => {}
        }
    }

    fn nothing(&self) -> RouteUpdate {
        RouteUpdate {
            route_id: self.id,
            name: None,
            way: None,
            password: None,
        }
    }

    /// What saving the field would change; `None` when it says what the core has.
    fn edit(
        &self,
        field: Field,
        card: &RouteCard,
        cx: &App,
    ) -> Result<Option<RouteUpdate>, SharedString> {
        let mut edit = self.nothing();
        let proxy = match &card.way {
            Way::Proxy(proxy) => Some(proxy),
            _ => None,
        };
        match (field, proxy) {
            (Field::Name, _) => {
                let name = RouteName::new(&self.name.read(cx).value())
                    .map_err(|problem| explain_text(problem, "profiles.name_empty", cx))?;
                edit.name = (name != card.name).then_some(name);
            }
            (Field::Address, Some(proxy)) => {
                let text = self.address.read(cx).value();
                // The reader of lists knows every way to write an address.
                let new = match parse_line(text.trim(), &Protocol::Unknown) {
                    Line::Proxy(listed) => listed.proxy,
                    Line::Unclear { address_first, .. } => address_first.proxy,
                    Line::Bad(problem) => return Err(words::line_problem(&problem, cx)),
                    // A proxy does not become a VPN: that is something new to add.
                    Line::Other(_) => {
                        return Err(words::line_problem(&LineProblem::Form, cx));
                    }
                };
                let new = Proxy {
                    host: new.host,
                    port: new.port,
                    ..proxy.clone()
                };
                edit.way = (new != *proxy).then_some(Way::Proxy(new));
            }
            (Field::Login, Some(proxy)) => {
                let new = Proxy {
                    login: self.login.read(cx).value().trim().to_owned(),
                    ..proxy.clone()
                };
                edit.way = (new != *proxy).then_some(Way::Proxy(new));
            }
            (Field::Password, Some(_)) => {
                let password = self.password.read(cx).value();
                edit.password = (!password.is_empty()).then(|| Password::new(password.to_string()));
            }
            (Field::Bridges, _) => {
                let bridges = self.bridges.read(cx).value();
                if let Way::Tor(tor) = &card.way
                    && !bridges.trim().is_empty()
                {
                    edit.password = Some(Password::new(bridges.to_string()));
                    edit.way = (tor.bridges != Bridges::Own).then(|| {
                        Way::Tor(Tor {
                            bridges: Bridges::Own,
                            ..tor.clone()
                        })
                    });
                }
            }
            (_, None) => {}
        }
        let is_change = edit != self.nothing();
        Ok(is_change.then_some(edit))
    }

    fn save(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card(cx) else { return };
        match self.edit(field, card, cx) {
            Ok(Some(edit)) => Self::send(field, edit, window, cx),
            Ok(None) => {}
            Err(problem) => {
                self.problem = Some((field, problem));
                cx.notify();
            }
        }
    }

    /// The panel goes away together with the field the person was typing in, before the field
    /// learns that it has been left.
    fn save_the_rest(&mut self, cx: &mut App) {
        let Some(card) = self.card(cx) else { return };
        let edits: Vec<RouteUpdate> = [Field::Name, Field::Address, Field::Login, Field::Password]
            .into_iter()
            .filter_map(|field| self.edit(field, card, cx).ok().flatten())
            .collect();
        for edit in edits {
            send(edit, cx, |_, _, _| {});
        }
    }

    fn send(field: Field, edit: RouteUpdate, window: &mut Window, cx: &mut Context<Self>) {
        let answer = Ui::global(cx).core.call(edit);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            // The panel may be closed by now; what was refused is then simply not saved.
            let _ = this.update_in(cx, |this, window, cx| {
                if answer.is_ok() && field == Field::Password {
                    // It is kept now, and nobody needs to see how long it is.
                    this.password
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                this.problem = answer
                    .err()
                    .map(|error| (field, window::explain(&error, cx)));
                cx.notify();
            });
        })
        .detach();
    }

    fn change_way(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        let edit = RouteUpdate {
            way: Some(way),
            ..self.nothing()
        };
        Self::send(Field::Address, edit, window, cx);
    }

    fn problem_of(&self, field: Field) -> Option<SharedString> {
        let problem = self.problem.as_ref().filter(|(at, _)| *at == field);
        problem.map(|(_, text)| text.clone())
    }

    fn head(&self, card: &RouteCard, cx: &App) -> impl IntoElement {
        let t = tokens(cx);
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
        let name = i18n::text("profiles.name", cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(125.))
            .px(metrics::CELL)
            .border_b_1()
            .border_color(t.line.cell)
            .child(picture(card, metrics::FLAG_LARGE, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .h(px(40.))
                            .child(TextField::new(&self.name, name).heading()),
                    )
                    .child(
                        div()
                            .px(px(12.))
                            .truncate()
                            .text_role(TextRole::Small)
                            .text_color(t.text.secondary)
                            .child(state),
                    ),
            )
    }

    /// The fields of a single proxy.
    fn proxy_rows(&self, proxy: &Proxy, cx: &mut Context<Self>) -> Vec<AnyElement> {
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
            let (this, proxy) = (this.clone(), proxy.clone());
            move |protocol: Protocol, window: &mut Window, cx: &mut App| {
                let way = Way::Proxy(Proxy {
                    protocol,
                    ..proxy.clone()
                });
                this.update(cx, |this, cx| this.change_way(way, window, cx));
            }
        };
        let kinds = MenuCell::new(
            "proxy-kind",
            i18n::text_with("proxies.kind_is", "name", &kind, cx),
            chosen(kind, None),
            entries::protocols(proxy.protocol.clone(), offered, choose),
        );
        let field = |key: &str, field: Field, input: &Entity<InputState>, cx: &App| {
            let name = i18n::text(key, cx);
            FormRow::new(name.clone())
                .problem(self.problem_of(field))
                .child(TextField::new(input, name))
                .into_any_element()
        };
        let mut rows = vec![
            field("proxies.address", Field::Address, &self.address, cx),
            FormRow::new(i18n::text("proxies.kind", cx))
                .child(kinds)
                .into_any_element(),
        ];
        if let Protocol::Shadowsocks { cipher } = proxy.protocol {
            let (this, proxy) = (this.clone(), proxy.clone());
            let ciphers = entries::ciphers(cipher, move |cipher, window, cx| {
                let way = Way::Proxy(Proxy {
                    protocol: Protocol::Shadowsocks { cipher },
                    ..proxy.clone()
                });
                this.update(cx, |this, cx| this.change_way(way, window, cx));
            });
            let name = i18n::text("proxies.cipher", cx);
            let cell = MenuCell::new(
                "proxy-cipher",
                name.clone(),
                chosen(cipher.name().into(), None),
                ciphers,
            );
            rows.push(FormRow::new(name).child(cell).into_any_element());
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
                let way = Way::Proxy(Proxy {
                    protocol: Protocol::Https {
                        server_name: server_name.clone(),
                        insecure: insecure_wanted,
                    },
                    ..proxy.clone()
                });
                let label = i18n::text(label, cx);
                Choice::new(label, *insecure == insecure_wanted, move |window, cx| {
                    let way = way.clone();
                    this.update(cx, |this, cx| this.change_way(way, window, cx));
                })
            });
            let name = i18n::text("proxies.certificate.title", cx);
            let choices = Choices::new("proxy-certificate", name.clone(), answers).wide();
            rows.push(FormRow::new(name).child(choices).into_any_element());
        }
        rows
    }

    /// The proxies of a chain in the order the traffic goes.
    fn chain_rows(hops: &[RouteId], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = tokens(cx);
        let this = cx.entity();
        let row = |ix: usize, id: RouteId| {
            let mut swapped = hops.to_vec();
            let up = ix > 0;
            if up {
                swapped.swap(ix - 1, ix);
            }
            let this = this.clone();
            let number = i18n::text_with("proxies.hop", "number", &(ix + 1).to_string(), cx);
            let earlier = IconCell::new(
                SharedString::from(format!("hop-up-{ix}")),
                Icon::Up,
                i18n::text("proxies.hop_up", cx),
                move |window, cx| {
                    let way = Way::Chain {
                        hops: swapped.clone(),
                    };
                    this.update(cx, |this, cx| this.change_way(way, window, cx));
                },
            )
            .enabled(up);
            FormRow::new(number)
                .child(Value::new(words::name(id, cx)))
                .child(
                    div()
                        .flex_none()
                        .border_l_1()
                        .border_color(t.line.cell)
                        .child(earlier),
                )
                .into_any_element()
        };
        hops.iter()
            .enumerate()
            .map(|(ix, id)| row(ix, *id))
            .collect()
    }

    /// A tunnel is what its file says: to change it, take another file.
    fn tunnel_rows(tunnel: &Tunnel, cx: &App) -> Vec<AnyElement> {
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
    fn tor_rows(&self, tor: &Tor, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let this = cx.entity();
        let countries = {
            let (this, tor) = (this.clone(), tor.clone());
            entries::countries(tor.country.clone(), move |country, window, cx| {
                let way = Way::Tor(Tor {
                    country,
                    ..tor.clone()
                });
                this.update(cx, |this, cx| this.change_way(way, window, cx));
            })
        };
        let is_own = self.has_own_bridges || tor.bridges == Bridges::Own;
        let current = if is_own { Bridges::Own } else { tor.bridges };
        let bridges = {
            let tor = tor.clone();
            entries::bridges(current, move |bridges, window, cx| {
                let tor = tor.clone();
                this.update(cx, |this, cx| {
                    this.has_own_bridges = bridges == Bridges::Own;
                    cx.notify();
                    // Bridges of their own are saved together with the first of them.
                    if bridges != Bridges::Own && bridges != tor.bridges {
                        this.change_way(Way::Tor(Tor { bridges, ..tor }), window, cx);
                    }
                });
            })
        };
        let menu = |id: &'static str, key: &str, value: SharedString, entries| {
            let name = i18n::text(key, cx);
            let cell = MenuCell::new(id, name.clone(), chosen(value, None), entries);
            FormRow::new(name).child(cell).into_any_element()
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
            let row = FormRow::new(name.clone())
                .stacked()
                .problem(self.problem_of(Field::Bridges))
                .child(TextArea::new(&self.bridges, name));
            rows.push(row.into_any_element());
        }
        rows
    }

    /// The same with a server of Xray and its link.
    fn server_rows(server: &Server, cx: &App) -> Vec<AnyElement> {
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

    /// What the last check has found out.
    fn exit_rows(report: &CheckReport, cx: &App) -> Vec<AnyElement> {
        let row = |key: &str, value: Option<SharedString>| {
            let value = value?;
            Some(
                FormRow::new(i18n::text(key, cx))
                    .child(Value::new(value))
                    .into_any_element(),
            )
        };
        let place = report.place.as_ref();
        let latency = report
            .latency_ms
            .map(|latency| words::milliseconds(latency, cx));
        let works = report.works();
        let rows = [
            row("proxies.exit", words::exit(report, cx)),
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
fn told(key: &str, value: String, cx: &App) -> AnyElement {
    FormRow::new(i18n::text(key, cx))
        .child(Value::new(SharedString::from(value)))
        .into_any_element()
}

impl Render for Details {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The proxy may have been deleted while its panel was open.
        let Some(card) = self.card(cx).cloned() else {
            return div().into_any_element();
        };
        let t = tokens(cx);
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
        let note_in = |text: SharedString, color| {
            div()
                .px(metrics::CELL)
                .py(px(12.))
                .border_b_1()
                .border_color(t.line.cell)
                .text_role(TextRole::Body)
                .text_color(color)
                .child(text)
        };
        let note = |text| note_in(text, t.signal.fg);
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
            .map(|last| Self::exit_rows(last, cx));
        let id = self.id;
        let label = if checking {
            "proxies.checking"
        } else {
            "proxies.check"
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .id("proxy-details")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.head(&card, cx))
                    .children(coming.map(|text| note_in(text, t.text.secondary)))
                    .children(trouble.map(note))
                    .children(gone.map(note))
                    .children(self.problem_of(Field::Name).map(note))
                    .children(rows)
                    .children(from)
                    .children(exit.into_iter().flatten()),
            )
            .child(
                div()
                    .flex_none()
                    .h(metrics::PAGE_BAR)
                    .border_t_1()
                    .border_color(t.line.cell)
                    .child(Action::new(
                        "check-proxy",
                        i18n::text(label, cx),
                        if checking {
                            ActionLook::Quiet
                        } else {
                            ActionLook::Main
                        },
                        move |_, cx| {
                            send(
                                RouteCheck {
                                    route_ids: vec![id],
                                },
                                cx,
                                |_, _, _| {},
                            );
                        },
                    )),
            )
            .into_any_element()
    }
}
