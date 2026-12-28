//! What proxies, their checks and their troubles are called (07 §4.2, §17).

use gpui_kit::{App, SharedString};
use hp_domain::RouteId;
use hp_domain::engine::{EngineState, EngineVersion};
use hp_domain::route::tor::{Bridges, Tor};
use hp_domain::route::tunnel::{Tunnel, TunnelProblem};
use hp_domain::route::xray::{ServerProblem, Speech};
use hp_domain::route::{
    Bare, CheckReport, ConfProblem, DatagramCheck, Exit, HopProblem, LineProblem, NetProblem,
    Place, Protocol, ProxyProblem, RouteCard, Way,
};

use crate::ui::{Ui, engines, i18n};

/// The name of a proxy; the direct way has words of its own.
pub fn name(id: RouteId, cx: &App) -> SharedString {
    if id == RouteId::DIRECT {
        return i18n::text("proxies.none", cx);
    }
    match Ui::global(cx).proxies.read(cx).card(id) {
        Some(card) => card.name.to_string().into(),
        None => i18n::text("proxies.unknown", cx),
    }
}

/// The names of protocols are the same in every language.
pub fn protocol(protocol: &Protocol, cx: &App) -> SharedString {
    match protocol {
        Protocol::Http => "HTTP".into(),
        Protocol::Https { .. } => "HTTPS".into(),
        Protocol::Socks4 => "SOCKS4".into(),
        Protocol::Socks5 => "SOCKS5".into(),
        Protocol::Shadowsocks { .. } => "Shadowsocks".into(),
        Protocol::Unknown => i18n::text("proxies.kind_unknown", cx),
    }
}

pub fn kind(card: &RouteCard, cx: &App) -> SharedString {
    match &card.way {
        Way::Proxy(proxy) => protocol(&proxy.protocol, cx),
        Way::Chain { .. } => i18n::text("proxies.chain", cx),
        Way::Tunnel(tunnel) if tunnel.mask.is_some() => "AmneziaWG".into(),
        Way::Tunnel(_) => "WireGuard".into(),
        Way::Xray(server) => match server.speech {
            Speech::Vless { .. } => "VLESS".into(),
            Speech::Vmess { .. } => "VMess".into(),
            Speech::Trojan => "Trojan".into(),
            Speech::Hysteria2 { .. } => "Hysteria2".into(),
        },
        Way::Tor(_) => "Tor".into(),
        Way::Direct => i18n::text("proxies.none", cx),
    }
}

/// How many profiles go through it.
pub fn used(card: &RouteCard, cx: &App) -> SharedString {
    match usize::try_from(card.profiles).unwrap_or(usize::MAX) {
        0 => i18n::text("proxies.unused", cx),
        count => i18n::text_counted("proxies.profiles", count, cx),
    }
}

/// `host:port`, or how long a chain is.
pub fn address(card: &RouteCard, cx: &App) -> SharedString {
    match &card.way {
        Way::Proxy(proxy) => proxy.address().into(),
        Way::Chain { hops } => i18n::text_counted("proxies.hops", hops.len(), cx),
        Way::Tunnel(tunnel) => servers(tunnel).into(),
        Way::Xray(server) => server.address().into(),
        Way::Tor(tor) => tor_country(tor, cx),
        Way::Direct => SharedString::default(),
    }
}

/// Where it comes out of Tor.
pub fn tor_country(tor: &Tor, cx: &App) -> SharedString {
    match &tor.country {
        Some(code) => country(code, cx),
        None => i18n::text("proxies.tor.any", cx),
    }
}

pub fn bridges(bridges: Bridges, cx: &App) -> SharedString {
    match bridges {
        Bridges::None => i18n::text("proxies.tor.no_bridges", cx),
        Bridges::Obfs4 => i18n::text("proxies.tor.obfs4", cx),
        Bridges::Snowflake => i18n::text("proxies.tor.snowflake", cx),
        Bridges::Own => i18n::text("proxies.tor.own", cx),
    }
}

/// Where a tunnel leads: `wg.example.com:51820`.
pub fn servers(tunnel: &Tunnel) -> String {
    let servers = tunnel.peers.iter();
    let servers = servers.map(|peer| format!("{}:{}", peer.host, peer.port));
    servers.collect::<Vec<_>>().join(", ")
}

pub fn country(code: &str, cx: &App) -> SharedString {
    let key = format!("country.{code}");
    let name = i18n::text(&key, cx);
    // A code without a name is still an answer.
    if *name == *key {
        code.to_owned().into()
    } else {
        name
    }
}

/// `Germany, Berlin`.
pub fn place(place: &Place, cx: &App) -> SharedString {
    let country = country(&place.country, cx);
    match &place.city {
        Some(city) if **city != *country => format!("{country}, {city}").into(),
        _ => country,
    }
}

pub fn milliseconds(latency: u32, cx: &App) -> SharedString {
    i18n::text_with("unit.milliseconds", "count", &latency.to_string(), cx)
}

/// The place and the speed of a proxy that works.
pub fn result(report: &CheckReport, cx: &App) -> SharedString {
    let place = match (&report.place, report.ip()) {
        (Some(found), _) => place(found, cx),
        (None, Some(ip)) => ip.to_string().into(),
        (None, None) => i18n::text("proxies.works", cx),
    };
    match report.latency_ms {
        Some(latency) => format!("{place}, {}", milliseconds(latency, cx)).into(),
        None => place,
    }
}

/// What is happening to a program that has not come yet, and whether it is bad news.
pub fn program(program: &EngineVersion, cx: &App) -> Option<(SharedString, bool)> {
    let name = &program.name;
    let with = |key: &str, value: &str| {
        let values = [("name", &**name), ("value", value)];
        SharedString::from(i18n::locale(cx).fill(key, &values))
    };
    Some(match program.state {
        EngineState::Installed | EngineState::Available | EngineState::Paused { .. } => {
            return None;
        }
        EngineState::Failed(problem) => {
            let problem = engines::explain(problem, cx);
            (with("proxies.program.failed", &problem), true)
        }
        _ => {
            let share = engines::progress(program).unwrap_or(0.) * 100.;
            (with("proxies.program.comes", &format!("{share:.0}")), false)
        }
    })
}

/// Why profiles cannot go this way.
pub fn trouble(report: &CheckReport, way: &Way, cx: &App) -> Option<SharedString> {
    if report.bare == Bare::Yes {
        return Some(i18n::text("broken.why.bare", cx));
    }
    if report.works() {
        // Where names are looked up here, pages simply go without IPv6 then.
        let country = report.ipv6_country.as_ref();
        let country = country.filter(|_| !matches!(way, Way::Tunnel(_)))?;
        let country = self::country(country, cx);
        return Some(i18n::text_with(
            "proxies.problem.ipv6",
            "country",
            &country,
            cx,
        ));
    }
    Some(match report.problem {
        // A VPN server never says what it does not like.
        Some(problem)
            if matches!(way, Way::Tunnel(_) | Way::Xray(_))
                && problem.problem == NetProblem::ServerSilent =>
        {
            i18n::text("proxies.problem.vpn_silent", cx)
        }
        Some(problem) => problem_of(problem, matches!(way, Way::Chain { .. }), cx),
        None => i18n::text("proxies.problem.exit_unknown", cx),
    })
}

/// In a chain the proxy is named by its number.
pub fn problem_of(problem: HopProblem, chain: bool, cx: &App) -> SharedString {
    let text = net_problem(problem.problem, cx);
    if chain {
        let number = (problem.hop + 1).to_string();
        let values = [("number", &*number), ("problem", &*text)];
        i18n::locale(cx)
            .fill("proxies.problem.in_chain", &values)
            .into()
    } else {
        text
    }
}

pub fn net_problem(problem: NetProblem, cx: &App) -> SharedString {
    let key = match problem {
        NetProblem::Open => return server_problem(ServerProblem::Open, cx),
        NetProblem::ServerNotFound => "server_not_found",
        NetProblem::ServerRefused => "server_refused",
        NetProblem::ServerSilent => "server_silent",
        NetProblem::Rejected => "rejected",
        NetProblem::Certificate => "certificate",
        NetProblem::Tls => "tls",
        NetProblem::SpeaksHttp => "speaks_http",
        NetProblem::SpeaksSocks5 => "speaks_socks5",
        NetProblem::Nonsense => "nonsense",
        NetProblem::UnknownKind => "unknown_kind",
        NetProblem::HungUp => "hung_up",
        NetProblem::ProgramMissing => "program_missing",
        NetProblem::ProgramBlocked => "program_blocked",
        NetProblem::ProgramFailed => "program_failed",
        NetProblem::TorSilent => "tor_silent",
        NetProblem::Moved => "moved",
        NetProblem::Unreachable
        | NetProblem::SiteRefused
        | NetProblem::SiteSilent
        | NetProblem::SiteNotFound
        | NetProblem::NoNetwork
        | NetProblem::Forbidden
        | NetProblem::Nowhere => "exit_unknown",
    };
    i18n::text(&format!("proxies.problem.{key}"), cx)
}

pub fn datagrams(check: DatagramCheck, cx: &App) -> SharedString {
    match check {
        DatagramCheck::Yes => i18n::text("proxies.udp.yes", cx),
        DatagramCheck::OtherAddress { ip } => {
            i18n::text_with("proxies.udp.other", "ip", &ip.to_string(), cx)
        }
        DatagramCheck::No | DatagramCheck::NotSupported => i18n::text("proxies.udp.no", cx),
    }
}

/// The address sites see.
pub fn exit(report: &CheckReport, cx: &App) -> Option<SharedString> {
    match &report.exit {
        Exit::Known { ip } => Some(ip.to_string().into()),
        Exit::Changing { .. } => Some(i18n::text("proxies.changing", cx)),
        Exit::Unknown { .. } => None,
    }
}

/// What is wrong with a server of Xray.
pub fn server_problem(problem: ServerProblem, cx: &App) -> SharedString {
    let key = match problem {
        ServerProblem::Key => "server_key",
        ServerProblem::Settings => "server_settings",
        ServerProblem::Old => "server_old",
        ServerProblem::Insecure => "server_insecure",
        ServerProblem::Open => "server_open",
    };
    i18n::text(&format!("proxies.line.{key}"), cx)
}

/// What is wrong with a line of a list.
pub fn line_problem(problem: &LineProblem, cx: &App) -> SharedString {
    let with = |key: &str, name: &str, value: &str| {
        i18n::text_with(&format!("proxies.line.{key}"), name, value, cx)
    };
    match problem {
        LineProblem::Form => i18n::text("proxies.line.form", cx),
        LineProblem::Host { text } => with("host", "text", text),
        LineProblem::Port { text } => with("port", "text", text),
        LineProblem::Scheme { scheme } => with("scheme", "scheme", scheme),
        LineProblem::Cipher { name } => with("cipher", "name", name),
        LineProblem::Plugin => i18n::text("proxies.line.plugin", cx),
        LineProblem::Proxy { reason } => proxy_problem(*reason, cx),
        LineProblem::Tunnel { reason } => file_problem(reason, cx),
        LineProblem::Carrier { name } => with("carrier", "name", name),
        LineProblem::Behind { name } => with("behind", "name", name),
        LineProblem::Server { reason } => server_problem(*reason, cx),
    }
}

pub fn proxy_problem(problem: ProxyProblem, cx: &App) -> SharedString {
    let key = match problem {
        ProxyProblem::Login => "proxy_login",
        ProxyProblem::LoginNotUsed => "proxy_login_not_used",
        ProxyProblem::Password => "proxy_password",
        ProxyProblem::PasswordNotUsed => "proxy_password_not_used",
        ProxyProblem::PasswordMissing => "proxy_password_missing",
        ProxyProblem::Key(_) => "proxy_key",
    };
    i18n::text(&format!("refusals.{key}"), cx)
}

/// What is wrong with the file of a VPN.
pub fn file_problem(problem: &ConfProblem, cx: &App) -> SharedString {
    match problem {
        ConfProblem::Missing { key } => i18n::text_with("proxies.file.missing", "key", key, cx),
        ConfProblem::Value { row, key } => {
            let row = row.to_string();
            let values = [("line", &*row), ("key", &**key)];
            i18n::locale(cx).fill("proxies.file.value", &values).into()
        }
        ConfProblem::Line { row } => {
            i18n::text_with("proxies.file.line", "line", &row.to_string(), cx)
        }
        ConfProblem::TooNew { .. } => i18n::text("proxies.file.too_new", cx),
        ConfProblem::Tunnel { reason } => tunnel_problem(*reason, cx),
    }
}

fn tunnel_problem(problem: TunnelProblem, cx: &App) -> SharedString {
    let key = match problem {
        TunnelProblem::Key => "key",
        TunnelProblem::Address | TunnelProblem::NoAddress => "address",
        TunnelProblem::TooManyDns => "dns",
        TunnelProblem::Mtu => "mtu",
        TunnelProblem::Peers => "peers",
        TunnelProblem::NoAllowed | TunnelProblem::AllowedTwice => "allowed",
        TunnelProblem::Junk | TunnelProblem::KindsMeet | TunnelProblem::Signature => "mask",
    };
    i18n::text(&format!("proxies.file.{key}"), cx)
}

/// Everything about a proxy a person may search for.
pub fn searched(card: &RouteCard, cx: &App) -> String {
    let place = card
        .last_check
        .as_ref()
        .and_then(|last| last.place.as_ref());
    let code = place.map_or("", |place| place.country.as_str());
    let place = place.map_or_default(|found| self::place(found, cx));
    let login = match &card.way {
        Way::Proxy(proxy) => proxy.login.as_str(),
        _ => "",
    };
    [
        card.name.as_str(),
        &address(card, cx),
        &kind(card, cx),
        code,
        &place,
        login,
    ]
    .join("\n")
}
