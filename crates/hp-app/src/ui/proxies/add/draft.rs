//! A proxy, a VPN or Tor as a person writes it down: field by field. Turns the fields into a
//! way online, and a whole link or file that was pasted back into the fields.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::num::NonZeroU16;

use hp_domain::host::Host;
use hp_domain::route::tor::{Bridges, Tor, TorProblem};
use hp_domain::route::tunnel::{TunnelProblem, read_key};
use hp_domain::route::xray::{Carrier, Cover, Server, ServerKeys, ServerProblem, Speech, Web};
use hp_domain::route::{
    Cipher, ConfProblem, Line, LineProblem, Listed, ListedProxy, Password, Protocol, Proxy,
    ProxyProblem, Way, is_conf, parse_any, parse_conf,
};
use hp_domain::subscription::address_of;

/// One field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    Name,
    Host,
    Port,
    Login,
    Password,
    OwnKey,
    OwnAddress,
    ServerKey,
    SharedKey,
    Dns,
    Mask,
    Id,
    Site,
    RealityKey,
    ShortId,
    Path,
    WebHost,
    MaskPassword,
    Ports,
    /// Bridges of Tor the person has got somewhere.
    Bridges,
}

impl Slot {
    pub const ALL: [Self; 20] = [
        Self::Name,
        Self::Host,
        Self::Port,
        Self::Login,
        Self::Password,
        Self::OwnKey,
        Self::OwnAddress,
        Self::ServerKey,
        Self::SharedKey,
        Self::Dns,
        Self::Mask,
        Self::Id,
        Self::Site,
        Self::RealityKey,
        Self::ShortId,
        Self::Path,
        Self::WebHost,
        Self::MaskPassword,
        Self::Ports,
        Self::Bridges,
    ];

    /// Nobody has to see it over the shoulder of the person.
    pub fn is_secret(self) -> bool {
        matches!(
            self,
            Self::Password | Self::OwnKey | Self::SharedKey | Self::MaskPassword
        )
    }

    /// It takes several lines.
    pub fn is_tall(self) -> bool {
        matches!(self, Self::Mask | Self::Bridges)
    }
}

/// What a person thinks of first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Proxy,
    Vpn,
    Tor,
}

impl Group {
    pub fn kinds(self) -> &'static [Kind] {
        match self {
            Self::Proxy => &Kind::PROXIES,
            Self::Vpn => &Kind::VPNS,
            Self::Tor => &[Kind::Tor],
        }
    }
}

/// What the way online is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The person does not know. It turns out at the first check.
    Any,
    Socks5,
    Http,
    Https,
    Socks4,
    Shadowsocks,
    WireGuard,
    AmneziaWg,
    Vless,
    Vmess,
    Trojan,
    Hysteria2,
    Tor,
}

impl Kind {
    const PROXIES: [Self; 6] = [
        Self::Any,
        Self::Socks5,
        Self::Http,
        Self::Https,
        Self::Socks4,
        Self::Shadowsocks,
    ];
    const VPNS: [Self; 6] = [
        Self::WireGuard,
        Self::AmneziaWg,
        Self::Vless,
        Self::Vmess,
        Self::Trojan,
        Self::Hysteria2,
    ];

    pub fn group(self) -> Group {
        match self {
            Self::Tor => Group::Tor,
            kind if Self::PROXIES.contains(&kind) => Group::Proxy,
            _ => Group::Vpn,
        }
    }

    /// It comes as a file and not as a link.
    pub fn is_tunnel(self) -> bool {
        matches!(self, Self::WireGuard | Self::AmneziaWg)
    }

    /// The same in every language. The first one has none of its own.
    pub fn name(self) -> &'static str {
        match self {
            Self::Any => "",
            Self::Socks5 => "SOCKS5",
            Self::Http => "HTTP",
            Self::Https => "HTTPS",
            Self::Socks4 => "SOCKS4",
            Self::Shadowsocks => "Shadowsocks",
            Self::WireGuard => "WireGuard",
            Self::AmneziaWg => "AmneziaWG",
            Self::Vless => "VLESS",
            Self::Vmess => "VMess",
            Self::Trojan => "Trojan",
            Self::Hysteria2 => "Hysteria 2",
            Self::Tor => "Tor",
        }
    }
}

/// What the talk with a server is put into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Tcp,
    WebSocket,
    Grpc,
    HttpUpgrade,
    Xhttp,
}

impl Transport {
    const ALL: [Self; 5] = [
        Self::Tcp,
        Self::WebSocket,
        Self::Grpc,
        Self::HttpUpgrade,
        Self::Xhttp,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Tcp => "TCP",
            Self::WebSocket => "WebSocket",
            Self::Grpc => "gRPC",
            Self::HttpUpgrade => "HTTPUpgrade",
            Self::Xhttp => "XHTTP",
        }
    }

    fn of(carrier: &Carrier) -> Self {
        match carrier {
            Carrier::Raw => Self::Tcp,
            Carrier::Ws(_) => Self::WebSocket,
            Carrier::Grpc { .. } => Self::Grpc,
            Carrier::Httpupgrade(_) => Self::HttpUpgrade,
            Carrier::Xhttp { .. } => Self::Xhttp,
        }
    }
}

/// What it looks like from outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shield {
    Reality,
    Tls,
    Open,
}

/// Why a field cannot stay as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    Empty,
    Host,
    Port,
    /// 32 bytes in base64.
    Key,
    /// `10.0.0.2/32`.
    Address,
    RealityKey,
    ShortId,
    Ports,
    /// Bridges of Tor.
    Bridge,
    Proxy(ProxyProblem),
    File(ConfProblem),
    /// The settings do not fit together.
    Settings,
    /// Nothing hides what goes to the server.
    Open,
}

pub type Refusal = (Slot, Reason);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub kind: Kind,
    pub cipher: Cipher,
    pub transport: Transport,
    pub shield: Shield,
    /// The flow `xtls-rprx-vision`.
    pub vision: bool,
    /// Any certificate of an HTTPS proxy will do.
    pub insecure: bool,
    pub tor: Tor,
    pub texts: BTreeMap<Slot, String>,
    /// The server a link has told of, with everything there is no field for.
    base: Option<Server>,
    /// Lines of a file there is no field for: of the computer and of the server.
    more: [String; 2],
}

impl Draft {
    pub fn new(kind: Kind) -> Self {
        let mut draft = Self {
            kind,
            cipher: Cipher::Aes256Gcm,
            transport: Transport::Tcp,
            shield: Shield::Tls,
            vision: false,
            insecure: false,
            tor: Tor::default(),
            texts: BTreeMap::new(),
            base: None,
            more: Default::default(),
        };
        draft.turn_into(kind);
        draft
    }

    /// Another kind. What was typed stays: the address is the same whatever the kind.
    pub fn turn_into(&mut self, kind: Kind) {
        if self.kind != kind {
            self.base = None;
            self.more = Default::default();
        }
        self.kind = kind;
        self.transport = if kind == Kind::Vmess {
            Transport::WebSocket
        } else {
            Transport::Tcp
        };
        self.shield = if kind == Kind::Vless {
            Shield::Reality
        } else {
            Shield::Tls
        };
        self.vision = kind == Kind::Vless;
    }

    pub fn shields(&self) -> &'static [Shield] {
        match self.kind {
            Kind::Vless => &[Shield::Reality, Shield::Tls, Shield::Open],
            Kind::Vmess => &[Shield::Tls, Shield::Open],
            Kind::Trojan => &[Shield::Tls, Shield::Reality],
            _ => &[],
        }
    }

    /// REALITY hides behind a site of its own, so nothing that looks like a site fits in it.
    pub fn transports(&self) -> &'static [Transport] {
        match (self.kind, self.shield) {
            (Kind::Vless | Kind::Trojan, Shield::Reality) => {
                &[Transport::Tcp, Transport::Grpc, Transport::Xhttp]
            }
            (Kind::Vless | Kind::Vmess | Kind::Trojan, _) => &Transport::ALL,
            _ => &[],
        }
    }

    pub fn hide_behind(&mut self, shield: Shield) {
        self.shield = shield;
        if !self.transports().contains(&self.transport) {
            self.transport = Transport::Tcp;
        }
    }

    pub fn can_have_vision(&self) -> bool {
        let is_encrypted = self.encryption().is_some();
        let is_bare = self.transport == Transport::Tcp;
        let is_covered = self.shield != Shield::Open;
        self.kind == Kind::Vless && Speech::takes_vision(is_encrypted, is_bare, is_covered)
    }

    /// The layer of its own a link of VLESS has told of.
    fn encryption(&self) -> Option<&String> {
        match &self.base.as_ref()?.speech {
            Speech::Vless { encryption, .. } => encryption.as_ref(),
            _ => None,
        }
    }

    /// The fields to fill in, in their order.
    pub fn slots(&self) -> Vec<Slot> {
        if self.kind == Kind::Tor {
            let own = (self.tor.bridges == Bridges::Own).then_some(Slot::Bridges);
            return own.into_iter().chain([Slot::Name]).collect();
        }
        let mut slots = vec![Slot::Host, Slot::Port];
        match self.kind {
            Kind::Any | Kind::Socks5 | Kind::Http | Kind::Https => {
                slots.extend([Slot::Login, Slot::Password]);
            }
            Kind::Socks4 => slots.push(Slot::Login),
            Kind::Shadowsocks => slots.push(Slot::Password),
            Kind::WireGuard | Kind::AmneziaWg => {
                slots.extend([
                    Slot::ServerKey,
                    Slot::OwnKey,
                    Slot::OwnAddress,
                    Slot::SharedKey,
                    Slot::Dns,
                ]);
                if self.kind == Kind::AmneziaWg {
                    slots.push(Slot::Mask);
                }
            }
            Kind::Vless | Kind::Vmess | Kind::Trojan => {
                slots.push(if self.kind == Kind::Trojan {
                    Slot::Password
                } else {
                    Slot::Id
                });
                match self.transport {
                    Transport::Tcp => {}
                    Transport::Grpc => slots.push(Slot::Path),
                    _ => slots.extend([Slot::Path, Slot::WebHost]),
                }
                match self.shield {
                    Shield::Open => {}
                    Shield::Tls => slots.push(Slot::Site),
                    Shield::Reality => {
                        slots.extend([Slot::Site, Slot::RealityKey, Slot::ShortId]);
                    }
                }
            }
            Kind::Hysteria2 => {
                slots.extend([Slot::Password, Slot::Site, Slot::MaskPassword, Slot::Ports]);
            }
            Kind::Tor => {}
        }
        slots.push(Slot::Name);
        slots
    }

    /// The same choices with other texts.
    pub fn with(&self, texts: BTreeMap<Slot, String>) -> Self {
        Self {
            texts,
            ..self.clone()
        }
    }

    fn text(&self, slot: Slot) -> &str {
        self.texts.get(&slot).map_or("", |text| text.trim())
    }

    fn needed(&self, slot: Slot) -> Result<&str, Refusal> {
        let text = self.text(slot);
        (!text.is_empty())
            .then_some(text)
            .ok_or((slot, Reason::Empty))
    }

    /// Whether the person may leave it empty.
    pub fn is_optional(&self, slot: Slot) -> bool {
        match slot {
            Slot::Password => self.kind.group() == Group::Proxy && self.kind != Kind::Shadowsocks,
            Slot::Name
            | Slot::Login
            | Slot::SharedKey
            | Slot::Dns
            | Slot::Site
            | Slot::ShortId
            | Slot::Path
            | Slot::WebHost
            | Slot::MaskPassword
            | Slot::Ports => true,
            _ => false,
        }
    }

    /// The way online and its secrets.
    pub fn build(&self) -> Result<(Way, Password), Refusal> {
        if self.kind == Kind::Tor {
            return self.tor();
        }
        let host = self.needed(Slot::Host)?;
        let host: Host = host.parse().map_err(|_| (Slot::Host, Reason::Host))?;
        let port = self.needed(Slot::Port)?;
        let port: NonZeroU16 = port.parse().map_err(|_| (Slot::Port, Reason::Port))?;
        match self.kind.group() {
            Group::Proxy => self.proxy(host, port),
            _ if self.kind.is_tunnel() => self.tunnel(&host, port),
            _ => self.server(host, port),
        }
    }

    fn tor(&self) -> Result<(Way, Password), Refusal> {
        let is_own = self.tor.bridges == Bridges::Own;
        let lines = if is_own { self.text(Slot::Bridges) } else { "" };
        self.tor.check(lines).map_err(|problem| {
            let reason = match problem {
                TorProblem::NoBridges => Reason::Empty,
                TorProblem::Bridge | TorProblem::Country => Reason::Bridge,
            };
            (Slot::Bridges, reason)
        })?;
        Ok((Way::Tor(self.tor.clone()), Password::new(lines.to_owned())))
    }

    fn proxy(&self, host: Host, port: NonZeroU16) -> Result<(Way, Password), Refusal> {
        let protocol = match self.kind {
            Kind::Http => Protocol::Http,
            Kind::Https => Protocol::Https {
                server_name: None,
                insecure: self.insecure,
            },
            Kind::Socks4 => Protocol::Socks4,
            Kind::Shadowsocks => Protocol::Shadowsocks {
                cipher: self.cipher,
            },
            Kind::Socks5 => Protocol::Socks5,
            _ => Protocol::Unknown,
        };
        // What another kind has asked for may still be written there.
        let shown = self.slots();
        let given = |slot: Slot| {
            if shown.contains(&slot) {
                self.text(slot)
            } else {
                ""
            }
        };
        let proxy = Proxy {
            protocol,
            host,
            port,
            login: given(Slot::Login).to_owned(),
        };
        let password = given(Slot::Password);
        proxy.check(password).map_err(|problem| {
            let slot = match problem {
                ProxyProblem::Login | ProxyProblem::LoginNotUsed => Slot::Login,
                _ => Slot::Password,
            };
            (slot, Reason::Proxy(problem))
        })?;
        Ok((Way::Proxy(proxy), Password::new(password.to_owned())))
    }

    /// Writes the file a provider would have given and has it read.
    fn tunnel(&self, host: &Host, port: NonZeroU16) -> Result<(Way, Password), Refusal> {
        for slot in [Slot::ServerKey, Slot::OwnKey, Slot::SharedKey] {
            let key = self.text(slot);
            let is_absent = key.is_empty() && slot == Slot::SharedKey;
            if !is_absent && read_key(self.needed(slot)?).is_none() {
                return Err((slot, Reason::Key));
            }
        }
        let address = self.needed(Slot::OwnAddress)?;
        let mut file = String::from("[Interface]\n");
        let mut line = |key: &str, value: &str| {
            if !value.is_empty() {
                // Writing into a String cannot fail.
                let _ = writeln!(file, "{key} = {value}");
            }
        };
        line("PrivateKey", self.text(Slot::OwnKey));
        line("Address", address);
        line("DNS", self.text(Slot::Dns));
        let mask = if self.kind == Kind::AmneziaWg {
            self.needed(Slot::Mask)?
        } else {
            ""
        };
        let above = file.lines().count();
        let [ours, theirs] = &self.more;
        let _ = write!(file, "{mask}\n{ours}\n[Peer]\n{theirs}\n");
        let _ = writeln!(file, "PublicKey = {}", self.text(Slot::ServerKey));
        let _ = writeln!(file, "Endpoint = {}", host.with_port(port.get()));
        let shared = self.text(Slot::SharedKey);
        if !shared.is_empty() {
            let _ = writeln!(file, "PresharedKey = {shared}");
        }
        if !theirs.to_ascii_lowercase().contains("allowedips") {
            file.push_str("AllowedIPs = 0.0.0.0/0, ::/0\n");
        }
        if !theirs.to_ascii_lowercase().contains("persistentkeepalive") {
            file.push_str("PersistentKeepalive = 25\n");
        }
        let conf = parse_conf(&file).map_err(|problem| match problem {
            ConfProblem::Value { ref key, .. } if key.eq_ignore_ascii_case("address") => {
                (Slot::OwnAddress, Reason::Address)
            }
            ConfProblem::Tunnel {
                reason: TunnelProblem::Address | TunnelProblem::NoAddress,
            } => (Slot::OwnAddress, Reason::Address),
            ConfProblem::Tunnel {
                reason: TunnelProblem::TooManyDns,
            } => (Slot::Dns, Reason::File(problem)),
            _ if self.kind == Kind::AmneziaWg => (Slot::Mask, Reason::File(below(above, problem))),
            _ => (Slot::OwnAddress, Reason::File(problem)),
        })?;
        Ok((Way::Tunnel(conf.tunnel), conf.keys))
    }

    fn server(&self, host: Host, port: NonZeroU16) -> Result<(Way, Password), Refusal> {
        let main_slot = if self.kind == Kind::Vless || self.kind == Kind::Vmess {
            Slot::Id
        } else {
            Slot::Password
        };
        let main = self.needed(main_slot)?;
        let known = self.base.as_ref();
        let speech = match (self.kind, known.map(|server| server.speech.clone())) {
            (Kind::Vless, _) => Speech::Vless {
                vision: self.vision && self.can_have_vision(),
                encryption: self.encryption().cloned(),
            },
            (Kind::Vmess, Some(speech @ Speech::Vmess { .. })) => speech,
            (Kind::Vmess, _) => Speech::Vmess {
                cipher: <_>::default(),
            },
            (Kind::Trojan, _) => Speech::Trojan,
            (_, known) => {
                let ports = self.text(Slot::Ports);
                let (up, down) = match known {
                    Some(Speech::Hysteria2 { up, down, .. }) => (up, down),
                    _ => (None, None),
                };
                Speech::Hysteria2 {
                    ports: (!ports.is_empty()).then(|| ports.to_owned()),
                    up,
                    down,
                }
            }
        };
        let mut server = Server {
            speech,
            host,
            port,
            carrier: self.carrier(known.map(|server| &server.carrier)),
            cover: self.cover(known.map(|server| &server.cover))?,
        };
        let mask = if self.kind == Kind::Hysteria2 {
            self.text(Slot::MaskPassword)
        } else {
            ""
        };
        let keys = ServerKeys {
            main: Password::new(main.to_owned()),
            mask: Password::new(mask.to_owned()),
        };
        match server.finish(&keys) {
            Ok(()) => Ok((Way::Xray(Box::new(server)), keys.write())),
            Err(ServerProblem::Key) => Err(Self::wrong_key(server, &keys)),
            Err(ServerProblem::Open) => Err((Slot::Host, Reason::Open)),
            Err(_) if self.kind == Kind::Hysteria2 => Err((Slot::Ports, Reason::Ports)),
            Err(_) => Err((main_slot, Reason::Settings)),
        }
    }

    /// Which of the two texts of REALITY is damaged. The main one is not: it only has to be
    /// there, and it is.
    fn wrong_key(mut server: Server, keys: &ServerKeys) -> Refusal {
        if let Cover::Reality { short_id, .. } = &mut server.cover {
            short_id.clear();
        }
        if server.check(keys) == Err(ServerProblem::Key) {
            (Slot::RealityKey, Reason::RealityKey)
        } else {
            (Slot::ShortId, Reason::ShortId)
        }
    }

    fn carrier(&self, known: Option<&Carrier>) -> Carrier {
        let path = self.text(Slot::Path).to_owned();
        let web = Web {
            path: path.clone(),
            host: self.text(Slot::WebHost).to_owned(),
        };
        if self.transports().is_empty() {
            return Carrier::Raw;
        }
        match (self.transport, known) {
            (Transport::Tcp, _) => Carrier::Raw,
            (Transport::WebSocket, _) => Carrier::Ws(web),
            (Transport::HttpUpgrade, _) => Carrier::Httpupgrade(web),
            (
                Transport::Grpc,
                Some(Carrier::Grpc {
                    multi, authority, ..
                }),
            ) => Carrier::Grpc {
                service: path,
                multi: *multi,
                authority: authority.clone(),
            },
            (Transport::Grpc, _) => Carrier::Grpc {
                service: path,
                multi: false,
                authority: String::new(),
            },
            (Transport::Xhttp, Some(Carrier::Xhttp { mode, extra, .. })) => Carrier::Xhttp {
                web,
                mode: mode.clone(),
                extra: extra.clone(),
            },
            (Transport::Xhttp, _) => Carrier::Xhttp {
                web,
                mode: String::new(),
                extra: <_>::default(),
            },
        }
    }

    fn cover(&self, known: Option<&Cover>) -> Result<Cover, Refusal> {
        let site = self.text(Slot::Site).to_owned();
        let shield = if self.kind == Kind::Hysteria2 {
            Shield::Tls
        } else {
            self.shield
        };
        Ok(match (shield, known) {
            (Shield::Open, _) => Cover::None,
            (Shield::Tls, known) => {
                let (browser, alpn, ech, pin, checked_name) = match known {
                    Some(Cover::Tls {
                        browser,
                        alpn,
                        ech,
                        pin,
                        checked_name,
                        ..
                    }) => (
                        *browser,
                        alpn.clone(),
                        ech.clone(),
                        pin.clone(),
                        checked_name.clone(),
                    ),
                    _ => Default::default(),
                };
                Cover::Tls {
                    name: site,
                    browser,
                    alpn,
                    ech,
                    pin,
                    checked_name,
                }
            }
            (Shield::Reality, known) => {
                let (browser, spider, mldsa) = match known {
                    Some(Cover::Reality {
                        browser,
                        spider,
                        mldsa,
                        ..
                    }) => (*browser, spider.clone(), mldsa.clone()),
                    _ => Default::default(),
                };
                Cover::Reality {
                    name: site,
                    browser,
                    public_key: self.needed(Slot::RealityKey)?.to_owned(),
                    short_id: self.text(Slot::ShortId).to_owned(),
                    spider,
                    mldsa,
                }
            }
        })
    }

    /// The fields after one proxy, link or file has been pasted. `None`: there are several, or
    /// one has more to it than there are fields.
    pub fn with_pasted(&self, text: &str) -> Result<Option<Self>, LineProblem> {
        if is_conf(text) {
            return Ok(Self::read_file(text));
        }
        let lines = text.lines().filter(|line| !line.trim().is_empty());
        if lines.count() > 1 || address_of(text).is_some() {
            return Ok(None);
        }
        // One line may still be a whole file.
        let Some(mut found) = parse_any(text, &Protocol::Unknown, 1) else {
            return Ok(None);
        };
        let (_, line) = found.pop().ok_or(LineProblem::Form)?;
        Ok(match line {
            Line::Proxy(listed)
            | Line::Unclear {
                address_first: listed,
                ..
            } => Some(self.with_proxy(&listed)),
            Line::Other(Listed {
                name,
                way: Way::Xray(server),
                password,
            }) => Some(Self::of_server(&server, &password, name.as_deref())),
            Line::Other(_) => None,
            Line::Bad(problem) => return Err(problem),
        })
    }

    fn put(&mut self, slot: Slot, text: impl Into<String>) {
        self.texts.insert(slot, text.into());
    }

    fn with_proxy(&self, listed: &ListedProxy) -> Self {
        let proxy = &listed.proxy;
        let kind = match proxy.protocol {
            Protocol::Http => Kind::Http,
            Protocol::Https { .. } => Kind::Https,
            Protocol::Socks4 => Kind::Socks4,
            Protocol::Shadowsocks { .. } => Kind::Shadowsocks,
            Protocol::Socks5 => Kind::Socks5,
            Protocol::Unknown => return self.with_address(listed),
        };
        let mut draft = Self::new(kind);
        match proxy.protocol {
            Protocol::Shadowsocks { cipher } => draft.cipher = cipher,
            Protocol::Https { insecure, .. } => draft.insecure = insecure,
            _ => {}
        }
        draft.with_address(listed)
    }

    /// An address says nothing of the kind, and often nothing but itself: the rest stays.
    fn with_address(&self, listed: &ListedProxy) -> Self {
        let mut draft = self.clone();
        draft.put(Slot::Host, listed.proxy.host.to_string());
        draft.put(Slot::Port, listed.proxy.port.to_string());
        let rest = [
            (Slot::Login, &*listed.proxy.login),
            (Slot::Password, listed.password.expose()),
            (Slot::Name, listed.name.as_deref().unwrap_or_default()),
        ];
        for (slot, text) in rest.into_iter().filter(|(_, text)| !text.is_empty()) {
            draft.put(slot, text);
        }
        draft
    }

    fn of_server(server: &Server, password: &Password, name: Option<&str>) -> Self {
        let (kind, vision) = match &server.speech {
            Speech::Vless { vision, .. } => (Kind::Vless, *vision),
            Speech::Vmess { .. } => (Kind::Vmess, false),
            Speech::Trojan => (Kind::Trojan, false),
            Speech::Hysteria2 { .. } => (Kind::Hysteria2, false),
        };
        let mut draft = Self::new(kind);
        draft.vision = vision;
        draft.transport = Transport::of(&server.carrier);
        draft.put(Slot::Host, server.host.to_string());
        draft.put(Slot::Port, server.port.to_string());
        draft.put(Slot::Name, name.unwrap_or_default());
        let keys = ServerKeys::read(password.expose());
        // One of the two is shown.
        draft.put(Slot::Id, keys.main.expose());
        draft.put(Slot::Password, keys.main.expose());
        draft.put(Slot::MaskPassword, keys.mask.expose());
        if let Speech::Hysteria2 {
            ports: Some(ports), ..
        } = &server.speech
        {
            draft.put(Slot::Ports, ports.clone());
        }
        match &server.carrier {
            Carrier::Raw => {}
            Carrier::Ws(web) | Carrier::Httpupgrade(web) | Carrier::Xhttp { web, .. } => {
                draft.put(Slot::Path, web.path.clone());
                draft.put(Slot::WebHost, web.host.clone());
            }
            Carrier::Grpc { service, .. } => draft.put(Slot::Path, service.clone()),
        }
        draft.shield = match &server.cover {
            Cover::None => Shield::Open,
            Cover::Tls { name, .. } => {
                draft.put(Slot::Site, name.clone());
                Shield::Tls
            }
            Cover::Reality {
                name,
                public_key,
                short_id,
                ..
            } => {
                draft.put(Slot::Site, name.clone());
                draft.put(Slot::RealityKey, public_key.clone());
                draft.put(Slot::ShortId, short_id.clone());
                Shield::Reality
            }
        };
        draft.base = Some(server.clone());
        draft
    }

    /// Takes a file apart. One that leads to several servers has no place in the fields.
    fn read_file(text: &str) -> Option<Self> {
        let conf = parse_conf(text).ok()?;
        if conf.tunnel.peers.len() != 1 {
            return None;
        }
        let kind = if conf.tunnel.mask.is_some() {
            Kind::AmneziaWg
        } else {
            Kind::WireGuard
        };
        let mut draft = Self::new(kind);
        let mut is_peer = false;
        let mut mask = Vec::new();
        for line in text.lines() {
            let line = line.trim_start_matches('\u{feff}');
            let line = line.split(['#', ';']).next().unwrap_or(line).trim();
            if line.starts_with('[') {
                is_peer = line.eq_ignore_ascii_case("[peer]");
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
            let is_of_mask = key.len() == 2 && key.starts_with(['s', 'h', 'i'])
                || ["jc", "jmin", "jmax"].contains(&key.as_str());
            let slot = match (is_peer, key.as_str()) {
                (false, "privatekey") => Slot::OwnKey,
                (false, "address") => Slot::OwnAddress,
                (false, "dns") => Slot::Dns,
                (true, "publickey") => Slot::ServerKey,
                (true, "presharedkey") => Slot::SharedKey,
                (true, "endpoint") => {
                    let peer = conf.tunnel.peers.first()?;
                    draft.put(Slot::Host, peer.host.to_string());
                    draft.put(Slot::Port, peer.port.to_string());
                    continue;
                }
                (false, _) if is_of_mask => {
                    mask.push(line.to_owned());
                    continue;
                }
                _ => {
                    let _ = writeln!(draft.more[usize::from(is_peer)], "{line}");
                    continue;
                }
            };
            // The same key may come twice, each with a part of the list.
            let before = draft.texts.remove(&slot);
            let whole = before.map(|before| format!("{before}, {value}"));
            draft.put(slot, whole.unwrap_or_else(|| value.to_owned()));
        }
        draft.put(Slot::Mask, mask.join("\n"));
        Some(draft)
    }
}

/// The person has written what stands `above` lines lower in the file, and counts from there.
fn below(above: usize, problem: ConfProblem) -> ConfProblem {
    let count = |row: usize| row.saturating_sub(above);
    match problem {
        ConfProblem::Value { row, key } => ConfProblem::Value {
            row: count(row),
            key,
        },
        ConfProblem::Line { row } => ConfProblem::Line { row: count(row) },
        problem => problem,
    }
}

#[cfg(test)]
mod tests {
    use hp_domain::route::parse_line;
    use hp_domain::route::tunnel::Tunnel;

    use super::*;

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    fn pasted(text: &str) -> Result<Option<Draft>, LineProblem> {
        Draft::new(Kind::Any).with_pasted(text)
    }

    fn proxy(way: Way) -> Option<Proxy> {
        match way {
            Way::Proxy(proxy) => Some(proxy),
            _ => None,
        }
    }

    fn tunnel(way: Way) -> Option<Tunnel> {
        match way {
            Way::Tunnel(tunnel) => Some(tunnel),
            _ => None,
        }
    }

    fn filled(kind: Kind, texts: &[(Slot, &str)]) -> Draft {
        let mut draft = Draft::new(kind);
        draft.put(Slot::Host, "proxy.example.com");
        draft.put(Slot::Port, "1080");
        for (slot, text) in texts {
            draft.put(*slot, *text);
        }
        draft
    }

    #[test]
    fn a_proxy_is_made_of_its_fields() {
        let draft = filled(
            Kind::Socks5,
            &[(Slot::Login, "alice"), (Slot::Password, "s3cret")],
        );
        let (way, password) = draft.build().unwrap();
        let proxy = proxy(way).unwrap();
        assert_eq!(proxy.address(), "proxy.example.com:1080");
        assert_eq!(
            (proxy.login.as_str(), password.expose()),
            ("alice", "s3cret")
        );
        // The password of the kind before is not sent to a kind without one.
        let mut old = draft;
        old.turn_into(Kind::Socks4);
        assert_eq!(old.build().unwrap().1, Password::default());
    }

    #[test]
    fn a_wrong_field_is_named() {
        let refused = |kind, slot, text| filled(kind, &[(slot, text)]).build().unwrap_err();
        assert_eq!(
            refused(Kind::Http, Slot::Host, "no way"),
            (Slot::Host, Reason::Host)
        );
        assert_eq!(
            refused(Kind::Http, Slot::Port, "70000"),
            (Slot::Port, Reason::Port)
        );
        assert_eq!(
            refused(Kind::Http, Slot::Port, ""),
            (Slot::Port, Reason::Empty)
        );
        assert_eq!(
            refused(Kind::Shadowsocks, Slot::Password, "").0,
            Slot::Password
        );
        assert_eq!(
            refused(Kind::WireGuard, Slot::ServerKey, "short"),
            (Slot::ServerKey, Reason::Key)
        );
        let mut vless = filled(
            Kind::Vless,
            &[(Slot::Id, "id"), (Slot::RealityKey, "short")],
        );
        assert_eq!(
            vless.build().unwrap_err(),
            (Slot::RealityKey, Reason::RealityKey)
        );
        vless.put(Slot::RealityKey, KEY.trim_end_matches('='));
        vless.put(Slot::ShortId, "xyz");
        assert_eq!(vless.build().unwrap_err(), (Slot::ShortId, Reason::ShortId));
    }

    #[test]
    fn a_vpn_is_made_of_its_fields() {
        let keys = [
            (Slot::ServerKey, KEY),
            (Slot::OwnKey, KEY),
            (Slot::OwnAddress, "10.0.0.2"),
        ];
        let (way, _) = filled(Kind::WireGuard, &keys).build().unwrap();
        let tunnel = tunnel(way).unwrap();
        assert_eq!(tunnel.peers[0].allowed.len(), 2);
        assert_eq!(tunnel.mask, None);

        let mut hidden = filled(Kind::AmneziaWg, &keys);
        assert_eq!(hidden.build().unwrap_err(), (Slot::Mask, Reason::Empty));
        // The line is counted in the field, whatever stands above it in the file.
        for dns in ["", "1.1.1.1"] {
            hidden.put(Slot::Dns, dns);
            hidden.put(Slot::Mask, "Jc = 4\nJmin = many\nJmax = 70");
            let key = "Jmin".to_owned();
            let wrong = Reason::File(ConfProblem::Value { row: 2, key });
            assert_eq!(hidden.build().unwrap_err(), (Slot::Mask, wrong));
        }
        hidden.put(Slot::Mask, "Jc = 4\nJmin = 40\nJmax = 70");
        let (way, _) = hidden.build().unwrap();
        assert!(matches!(way, Way::Tunnel(tunnel) if tunnel.mask.is_some()));

        for (kind, slot) in [
            (Kind::Trojan, Slot::Password),
            (Kind::Hysteria2, Slot::Password),
            (Kind::Vmess, Slot::Id),
        ] {
            let (way, password) = filled(kind, &[(slot, "secret")]).build().unwrap();
            assert!(matches!(way, Way::Xray(_)), "{kind:?}");
            assert_eq!(password.expose(), "secret");
        }
    }

    #[test]
    fn what_is_pasted_falls_into_the_fields_and_comes_out_the_same() {
        let reality = "vless://0a1b2c3d-0000-4000-8000-000000000001@203.0.113.5:443?\
            security=reality&sni=www.example.com&fp=firefox&pbk=\
            AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8&sid=ab12&spx=%2F&flow=xtls-rprx-vision\
            &type=tcp#Work";
        let file = format!(
            "[Interface]\nPrivateKey = {KEY}\nAddress = 10.66.0.2/32\nDNS = 10.66.0.1\n\
             MTU = 1400\nJc = 4\nJmin = 40\nJmax = 70\n[Peer]\nPublicKey = {KEY}\n\
             PresharedKey = {KEY}\nEndpoint = [2001:db8::7]:51820\nAllowedIPs = 0.0.0.0/0\n"
        );
        for text in [
            "socks5://alice:s3cret@proxy.example.com:1080",
            "https://alice:s3cret@203.0.113.5:8443",
            "trojan://secret@203.0.113.5:443?security=tls&sni=a.example&type=ws&path=%2Fws",
            "hysteria2://secret@203.0.113.5:443?sni=a.example&obfs=salamander&obfs-password=x",
            "vless://id@203.0.113.5:443?encryption=mlkem768x25519plus.native.1rtt.a&security=none\
             &flow=xtls-rprx-vision&type=tcp",
            "vless://id@203.0.113.5:443?encryption=mlkem768x25519plus.native.1rtt.a&security=tls\
             &flow=xtls-rprx-vision&type=xhttp&vcn=b.example",
            reality,
            &file,
        ] {
            let draft = pasted(text).unwrap().unwrap();
            let made = draft.build().unwrap();
            let meant = if is_conf(text) {
                let conf = parse_conf(text).unwrap();
                (Way::Tunnel(conf.tunnel), conf.keys)
            } else {
                let listed = match parse_line(text, &Protocol::Unknown) {
                    Line::Proxy(listed) => Some(listed.into()),
                    Line::Other(listed) => Some(listed),
                    _ => None,
                };
                let listed: Listed = listed.unwrap();
                (listed.way, listed.password)
            };
            // A file without a keepalive gets the usual one: without it a VPN falls silent.
            let same = match (&made.0, &meant.0) {
                (Way::Tunnel(one), Way::Tunnel(other)) => {
                    one.addresses == other.addresses
                        && one.mask == other.mask
                        && one.mtu == other.mtu
                        && one.peers[0].host == other.peers[0].host
                        && one.peers[0].allowed == other.peers[0].allowed
                }
                (one, other) => one == other,
            };
            assert!(same && made.1 == meant.1, "{text}: {made:?}");
        }
        let plain = pasted("203.0.113.5:1080:alice:s3cret").unwrap().unwrap();
        assert_eq!((plain.kind, plain.text(Slot::Login)), (Kind::Any, "alice"));
    }

    #[test]
    fn what_has_no_place_in_the_fields_is_told_from_what_is_wrong() {
        let one = r#"{"type":"socks","server":"1.1.1.1","server_port":1}"#;
        let two = format!(r#"{{"outbounds":[{one},{one}]}}"#);
        let vpn = format!(
            r#"{{"endpoints":[{{"type":"wireguard","address":"10.8.1.2/32","private_key":"{KEY}",
            "peers":[{{"address":"h.example","port":1,"public_key":"{KEY}"}}]}}]}}"#
        )
        .replace('\n', "");
        for text in [
            "1.1.1.1:80\n2.2.2.2:80",
            "https://example.com/list",
            &two,
            &vpn,
        ] {
            assert_eq!(pasted(text), Ok(None), "{text}");
        }
        let id = "0a1b2c3d-0000-4000-8000-000000000001";
        for (text, wanted) in [
            (String::new(), LineProblem::Form),
            ("hello".to_owned(), LineProblem::Form),
            (
                format!("vless://{id}@h.example:443?type=kcp#NL Server"),
                LineProblem::Carrier { name: "kcp".into() },
            ),
            (
                format!("vless://{id}@h.example:80?security=none&type=ws"),
                ServerProblem::Open.into(),
            ),
        ] {
            assert_eq!(pasted(&text), Err(wanted), "{text}");
        }
    }

    #[test]
    fn a_link_may_have_spaces_in_its_name_and_a_file_may_be_one_line() {
        let id = "0a1b2c3d-0000-4000-8000-000000000001";
        let link = pasted(&format!(
            "vless://{id}@h.example:443?security=tls#NL Server 1"
        ));
        let link = link.unwrap().unwrap();
        assert_eq!(
            (link.kind, link.text(Slot::Name)),
            (Kind::Vless, "NL Server 1")
        );
        let file = format!(
            r#"{{"outbounds":[{{"type":"vless","tag":"NL 1","server":"h.example","server_port":443,"uuid":"{id}","tls":{{"enabled":true}}}},{{"type":"direct","tag":"direct"}}]}}"#
        );
        let file = pasted(&file).unwrap().unwrap();
        assert_eq!((file.kind, file.text(Slot::Name)), (Kind::Vless, "NL 1"));
    }

    #[test]
    fn a_server_without_a_cover_is_only_for_the_home_network() {
        let mut open = filled(Kind::Vless, &[(Slot::Id, "id")]);
        open.hide_behind(Shield::Open);
        assert_eq!(open.build().unwrap_err(), (Slot::Host, Reason::Open));
        open.put(Slot::Host, "192.168.1.2");
        assert!(open.build().is_ok());
    }

    #[test]
    fn a_server_behind_a_site_is_asked_for_the_site() {
        let mut draft = filled(
            Kind::Trojan,
            &[(Slot::Password, "a"), (Slot::WebHost, "cdn.example")],
        );
        draft.transport = Transport::WebSocket;
        let name = |draft: &Draft| match draft.build().unwrap().0 {
            Way::Xray(server) => match server.cover {
                Cover::Tls { name, .. } => name,
                _ => String::new(),
            },
            _ => String::new(),
        };
        assert_eq!(name(&draft), "cdn.example");
        draft.put(Slot::Site, "other.example");
        assert_eq!(name(&draft), "other.example");
    }

    #[test]
    fn a_pasted_address_leaves_the_rest_as_it_is() {
        let filled = filled(
            Kind::Http,
            &[(Slot::Login, "alice"), (Slot::Password, "s3cret")],
        );
        let moved = filled.with_pasted("203.0.113.5:8080").unwrap().unwrap();
        let texts =
            [Slot::Host, Slot::Port, Slot::Login, Slot::Password].map(|slot| moved.text(slot));
        assert_eq!(texts, ["203.0.113.5", "8080", "alice", "s3cret"]);
        assert_eq!(moved.kind, Kind::Http);
        let vpn = Draft::new(Kind::WireGuard).with_pasted("vpn.example.com:51820");
        assert_eq!(vpn.unwrap().unwrap().kind, Kind::WireGuard);
        // A link says everything.
        let whole = filled.with_pasted("socks5://203.0.113.5:1080").unwrap();
        let whole = whole.unwrap();
        assert_eq!((whole.kind, whole.text(Slot::Login)), (Kind::Socks5, ""));
    }

    #[test]
    fn tor_needs_nothing_but_own_bridges() {
        let mut tor = Draft::new(Kind::Tor);
        assert!(matches!(tor.build(), Ok((Way::Tor(_), _))));
        tor.tor.bridges = Bridges::Own;
        assert_eq!(tor.build().unwrap_err(), (Slot::Bridges, Reason::Empty));
        tor.put(Slot::Bridges, "hello");
        assert_eq!(tor.build().unwrap_err(), (Slot::Bridges, Reason::Bridge));
    }

    #[test]
    fn reality_does_not_go_through_what_looks_like_a_site() {
        let mut draft = Draft::new(Kind::Vless);
        draft.hide_behind(Shield::Tls);
        draft.transport = Transport::WebSocket;
        draft.hide_behind(Shield::Reality);
        assert_eq!(draft.transport, Transport::Tcp);
    }
}
