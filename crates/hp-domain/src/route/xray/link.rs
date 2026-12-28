//! Links of servers (03 §9.3) and back. Other formats are read by way of the same parameters.

use std::collections::HashMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use percent_encoding::utf8_percent_encode;
use serde_json::{Map, Value, json};

use super::{
    Browser, Carrier, Cover, Extra, Server, ServerKeys, ServerProblem, Speech, VmessCipher, Web,
};
use crate::route::list::{ESCAPED, address_of, decoded, from_base64, without_name};
use crate::route::{LineProblem, Listed, Password, Way};

const HTTPS: &str = "443";

/// What is told about a server, by the names links have for it.
#[derive(Debug, Default)]
pub struct Params(HashMap<String, String>);

impl Params {
    pub fn from_query(query: &str) -> Self {
        let pairs = query.split('&').filter_map(|pair| pair.split_once('='));
        Self(
            pairs
                .map(|(key, value)| (key.to_owned(), decoded(value)))
                .collect(),
        )
    }

    pub fn put(&mut self, key: &str, value: impl Into<String>) {
        self.0.insert(key.to_owned(), value.into());
    }

    /// Empty when nothing is told.
    fn get(&self, key: &str) -> &str {
        self.0.get(key).map_or("", String::as_str)
    }

    fn text(&self, key: &str) -> String {
        self.get(key).to_owned()
    }

    fn is_on(&self, key: &str) -> bool {
        let told = self.get(key);
        told == "1" || told.eq_ignore_ascii_case("true")
    }

    fn number(&self, key: &str) -> Option<u32> {
        self.get(key).trim().parse().ok()
    }

    /// `100`, `100 mbps`, `1 Gbps`: in megabits a second. A large `B` counts bytes.
    fn speed(&self, key: &str) -> Option<u32> {
        let text = self.get(key).trim();
        let end = text.find(|c: char| !c.is_ascii_digit());
        let (number, unit) = text.split_at(end.unwrap_or(text.len()));
        let unit = unit.trim_start();
        let bits = match unit.to_ascii_lowercase().trim_end_matches("bps") {
            "" if unit.is_empty() => 1_000_000,
            "" => 1,
            "k" | "kb" => 1_000,
            "m" | "mb" => 1_000_000,
            "g" | "gb" => 1_000_000_000,
            "t" | "tb" => 1_000_000_000_000,
            _ => return None,
        };
        let in_a_byte = if unit.ends_with("Bps") { 8 } else { 1 };
        let speed = number.parse::<u64>().ok()?.checked_mul(bits * in_a_byte)?;
        // Zero is how "nobody knows" is written. Anything else is at least the slowest line.
        let megabits = (speed > 0).then(|| (speed / 1_000_000).max(1))?;
        megabits.try_into().ok()
    }
}

/// `None`: a link of another kind.
pub fn read(scheme: &str, rest: &str) -> Option<Result<Listed, LineProblem>> {
    match scheme {
        "vmess" => Some(vmess_of_base64(rest).unwrap_or_else(|| from_url(scheme, rest))),
        "vless" | "trojan" | "hysteria2" | "hy2" => Some(from_url(scheme, rest)),
        _ => None,
    }
}

fn from_url(scheme: &str, rest: &str) -> Result<Listed, LineProblem> {
    let (rest, name) = without_name(rest);
    let (main, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (secret, address) = main.rsplit_once('@').ok_or(LineProblem::Form)?;
    let address = address.trim_end_matches('/');
    server(
        scheme,
        address,
        &decoded(secret),
        Params::from_query(query),
        name,
    )
}

/// Puts a server together out of what is told about it. `address` is `host:port`; Hysteria2
/// may have several ports there, or none.
pub fn server(
    kind: &str,
    address: &str,
    secret: &str,
    mut params: Params,
    name: Option<String>,
) -> Result<Listed, LineProblem> {
    let is_hysteria = matches!(kind, "hysteria2" | "hy2");
    take_masks(&mut params, is_hysteria)?;
    let mut mask = String::new();
    let mut listed_ports = None;
    let (host, port) = if is_hysteria {
        let (host, ports) = host_and_ports(address);
        let ports = Some(params.get("mport"))
            .filter(|ports| !ports.is_empty())
            .unwrap_or(ports);
        let first = ports.split([',', '-']).next().unwrap_or(ports);
        listed_ports = (first != ports).then(|| ports.to_owned());
        address_of(host, first)?
    } else {
        let (host, port) = address.rsplit_once(':').ok_or(LineProblem::Form)?;
        address_of(host, port)?
    };
    let speech = match kind {
        "vless" => Speech::Vless {
            vision: params.get("flow").starts_with("xtls-rprx-vision"),
            encryption: Some(params.text("encryption"))
                .filter(|encryption| !matches!(encryption.as_str(), "" | "none")),
        },
        "vmess" => {
            if params.number("aid").is_some_and(|aid| aid > 0) {
                return Err(ServerProblem::Old.into());
            }
            Speech::Vmess {
                cipher: VmessCipher::from_name(params.get("encryption")).unwrap_or_default(),
            }
        }
        "trojan" => Speech::Trojan,
        _ => {
            match params.get("obfs") {
                "" | "none" => {}
                "salamander" => mask = params.text("obfs-password"),
                other => return Err(carrier_problem(other)),
            }
            if mask.is_empty() && params.get("obfs") == "salamander" {
                return Err(ServerProblem::Key.into());
            }
            Speech::Hysteria2 {
                ports: listed_ports,
                up: params.speed("up"),
                down: params.speed("down"),
            }
        }
    };
    let carrier = if is_hysteria {
        Carrier::Raw
    } else {
        carrier(&params)?
    };
    let security = match params.get("security") {
        "" if is_hysteria || kind == "trojan" => "tls",
        told => told,
    };
    let cover = cover(security, &params)?;
    let mut server = Server {
        speech,
        host,
        port,
        carrier,
        cover,
    };
    let keys = ServerKeys {
        main: Password::new(secret.to_owned()),
        mask: Password::new(mask),
    };
    server.finish(&keys)?;
    Ok(Listed {
        name,
        way: Way::Xray(Box::new(server)),
        password: keys.write(),
    })
}

/// `[2001:db8::1]:443,5000-6000` and `hy.example.com`.
fn host_and_ports(address: &str) -> (&str, &str) {
    let host_ends = address.rfind(']').map_or(0, |bracket| bracket + 1);
    match address[host_ends..].find(':') {
        Some(colon) => (
            &address[..host_ends + colon],
            &address[host_ends + colon + 1..],
        ),
        None => (address, HTTPS),
    }
}

/// Xray calls masks (`finalmask`) whatever is put over the bytes themselves. Two of them have names
/// of their own in the links of Hysteria2. The server does not notice those that only cut or blur
/// what is sent, but any other one it wears as well.
fn take_masks(params: &mut Params, is_hysteria: bool) -> Result<(), LineProblem> {
    if params.get("fm").is_empty() {
        return Ok(());
    }
    let told: Value =
        serde_json::from_str(params.get("fm")).map_err(|_| ServerProblem::Settings)?;
    let masks = ["tcp", "udp"].map(|kind| told[kind].as_array());
    for mask in masks.into_iter().flatten().flatten() {
        let settings = &mask["settings"];
        match text(mask.get("type")).to_ascii_lowercase().as_str() {
            "salamander" if is_hysteria && settings["packetSize"].is_null() => {
                params.put("obfs", "salamander");
                params.put("obfs-password", text(settings.get("password")));
            }
            "udphop" if is_hysteria => params.put("mport", text(settings.get("remotePorts"))),
            "fragment" | "noise" | "udphop" => {}
            other => return Err(carrier_problem(other)),
        }
    }
    for (key, theirs) in [("up", "brutalUp"), ("down", "brutalDown")] {
        if let Some(speed) = told["quicParams"].get(theirs) {
            let speed = text(Some(speed));
            // A bare number is of bits here, and of megabits in a link.
            let is_bare = !speed.contains(char::is_alphabetic);
            params.put(key, speed + if is_bare { "bps" } else { "" });
        }
    }
    Ok(())
}

pub fn carrier_problem(name: &str) -> LineProblem {
    LineProblem::Carrier {
        name: name.chars().take(20).collect(),
    }
}

/// The cover of a connection that has nothing else around it. The older kinds of proxies know no
/// other connections.
pub fn cover_of_bare(params: &mut Params) -> Result<&str, LineProblem> {
    take_masks(params, false)?;
    if carrier(params)? != Carrier::Raw {
        return Err(carrier_problem(params.get("type")));
    }
    Ok(match params.get("security") {
        "none" => "",
        told => told,
    })
}

fn carrier(params: &Params) -> Result<Carrier, LineProblem> {
    let web = || Web {
        path: params.text("path"),
        host: params.text("host"),
    };
    Ok(match params.get("type") {
        "" | "tcp" | "raw" => match params.get("headerType") {
            "" | "none" => Carrier::Raw,
            other => return Err(carrier_problem(other)),
        },
        "ws" | "websocket" => Carrier::Ws(web()),
        "httpupgrade" => Carrier::Httpupgrade(web()),
        "grpc" => Carrier::Grpc {
            service: params.text("serviceName"),
            multi: params.get("mode") == "multi",
            authority: params.text("authority"),
        },
        "xhttp" | "splithttp" => Carrier::Xhttp {
            web: web(),
            mode: params.text("mode"),
            extra: extra(params.get("extra"))?,
        },
        other => return Err(carrier_problem(other)),
    })
}

fn extra(text: &str) -> Result<Extra, ServerProblem> {
    if text.is_empty() {
        return Ok(Extra::default());
    }
    serde_json::from_str(text).map_err(|_| ServerProblem::Settings)
}

fn cover(security: &str, params: &Params) -> Result<Cover, LineProblem> {
    let browser = Browser::from_name(params.get("fp"));
    let name = params.text("sni");
    let list = |text: &str| -> Vec<String> {
        let parts = text.split(',').map(str::trim);
        parts
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect()
    };
    Ok(match security {
        "" | "none" => Cover::None,
        "tls" | "xtls" => {
            let pins = [params.get("pcs"), params.get("pinSHA256")];
            let pins = pins.into_iter().find(|pins| !pins.is_empty());
            let pins = pins.unwrap_or_default().replace(':', "");
            let pin = list(&pins.to_ascii_lowercase()).join(",");
            let checked_name = list(params.get("vcn")).join(",");
            let trusts_all = ["allowInsecure", "insecure"]
                .iter()
                .any(|key| params.is_on(key));
            if trusts_all && pin.is_empty() && checked_name.is_empty() {
                return Err(ServerProblem::Insecure.into());
            }
            Cover::Tls {
                name,
                browser,
                alpn: list(params.get("alpn")),
                ech: params.text("ech"),
                pin,
                checked_name,
            }
        }
        "reality" => Cover::Reality {
            name,
            browser,
            public_key: params.get("pbk").trim_end_matches('=').to_owned(),
            short_id: params.text("sid"),
            spider: params.text("spx"),
            mldsa: params.text("pqv"),
        },
        other => return Err(carrier_problem(other)),
    })
}

/// Numbers come as texts and as numbers. What is missing is empty.
fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

/// The form of v2rayN: JSON in base64. `None`: it is not one.
fn vmess_of_base64(rest: &str) -> Option<Result<Listed, LineProblem>> {
    let json = from_base64(rest.split(['#', '?']).next()?)?;
    let told: Map<String, Value> = serde_json::from_str(&json).ok()?;
    let text = |key: &str| text(told.get(key));
    let mut params = Params::default();
    for (ours, theirs) in [
        ("aid", "aid"),
        ("encryption", "scy"),
        ("type", "net"),
        ("host", "host"),
        ("path", "path"),
        ("security", "tls"),
        ("sni", "sni"),
        ("alpn", "alpn"),
        ("fp", "fp"),
        ("insecure", "insecure"),
        ("pbk", "pbk"),
        ("sid", "sid"),
        ("spx", "spx"),
        ("pqv", "pqv"),
        ("pcs", "pcs"),
        ("vcn", "vcn"),
        ("ech", "ech"),
        ("extra", "extra"),
        ("fm", "fm"),
    ] {
        params.put(ours, text(theirs));
    }
    match text("net").as_str() {
        // The same two fields mean other things here.
        "grpc" => {
            params.put("serviceName", text("path"));
            params.put("authority", text("host"));
            params.put("mode", text("type"));
        }
        "" | "tcp" | "raw" => params.put("headerType", text("type")),
        "xhttp" => params.put("mode", text("type")),
        _ => {}
    }
    let host = text("add");
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host
    };
    let address = format!("{host}:{}", text("port"));
    let name = Some(text("ps").trim().to_owned()).filter(|name| !name.is_empty());
    Some(server("vmess", &address, &text("id"), params, name))
}

/// See [`Server::link`].
pub fn write(name: &str, server: &Server, keys: Option<&ServerKeys>) -> String {
    let secret = keys.map_or("", |keys| keys.main.expose());
    let mut params: Vec<(&str, String)> = Vec::new();
    let mut put = |key, value: &str| {
        if !value.is_empty() {
            params.push((key, value.to_owned()));
        }
    };
    let mut address = server.address();
    let scheme = match &server.speech {
        Speech::Vless { vision, encryption } => {
            put("encryption", encryption.as_deref().unwrap_or("none"));
            put("flow", if *vision { "xtls-rprx-vision" } else { "" });
            "vless"
        }
        Speech::Vmess { cipher } => {
            put("encryption", cipher.name());
            "vmess"
        }
        Speech::Trojan => "trojan",
        Speech::Hysteria2 { ports, up, down } => {
            if let Some(ports) = ports {
                let port = server.port.to_string();
                address.truncate(address.len() - port.len());
                address.push_str(ports);
            }
            for (key, speed) in [("up", up), ("down", down)] {
                put(key, &speed.map_or_default(|speed| speed.to_string()));
            }
            if let Some(keys) = keys.filter(|keys| !keys.mask.is_empty()) {
                put("obfs", "salamander");
                put("obfs-password", keys.mask.expose());
            }
            "hysteria2"
        }
    };
    let is_hysteria = scheme == "hysteria2";
    match &server.carrier {
        Carrier::Raw if is_hysteria => {}
        Carrier::Raw => put("type", "tcp"),
        Carrier::Ws(web) | Carrier::Httpupgrade(web) | Carrier::Xhttp { web, .. } => {
            put(
                "type",
                match &server.carrier {
                    Carrier::Ws(_) => "ws",
                    Carrier::Httpupgrade(_) => "httpupgrade",
                    _ => "xhttp",
                },
            );
            put("path", &web.path);
            put("host", &web.host);
            if let Carrier::Xhttp { mode, extra, .. } = &server.carrier {
                put("mode", mode);
                if !extra.is_empty() {
                    put("extra", &json!(extra).to_string());
                }
            }
        }
        Carrier::Grpc {
            service,
            multi,
            authority,
        } => {
            put("type", "grpc");
            put("serviceName", service);
            put("mode", if *multi { "multi" } else { "gun" });
            put("authority", authority);
        }
    }
    match &server.cover {
        Cover::None => put("security", "none"),
        Cover::Tls {
            name,
            browser,
            alpn,
            ech,
            pin,
            checked_name,
        } => {
            if !is_hysteria {
                put("security", "tls");
                put("fp", browser.name());
                put("alpn", &alpn.join(","));
            }
            put("sni", name);
            put("ech", ech);
            put(if is_hysteria { "pinSHA256" } else { "pcs" }, pin);
            put("vcn", checked_name);
        }
        Cover::Reality {
            name,
            browser,
            public_key,
            short_id,
            spider,
            mldsa,
        } => {
            put("security", "reality");
            put("sni", name);
            put("fp", browser.name());
            put("pbk", public_key);
            put("sid", short_id);
            put("spx", spider);
            put("pqv", mldsa);
        }
    }
    if scheme == "vmess" {
        return vmess_as_base64(name, server, secret, &params);
    }
    let escaped = |text: &str| utf8_percent_encode(text, ESCAPED).to_string();
    let query: Vec<_> = params
        .iter()
        .map(|(key, value)| format!("{key}={}", escaped(value)))
        .collect();
    let (secret, name) = (escaped(secret), escaped(name));
    format!("{scheme}://{secret}@{address}?{}#{name}", query.join("&"))
}

/// Not every program reads the links of `VMess` that look like the others.
fn vmess_as_base64(name: &str, server: &Server, id: &str, params: &[(&str, String)]) -> String {
    let get = |key: &str| {
        let found = params.iter().find(|(known, _)| *known == key);
        found.map_or("", |(_, value)| value.as_str())
    };
    let (path, host, kind) = match &server.carrier {
        Carrier::Grpc { .. } => (get("serviceName"), get("authority"), get("mode")),
        Carrier::Xhttp { .. } => (get("path"), get("host"), get("mode")),
        _ => (get("path"), get("host"), "none"),
    };
    let security = match get("security") {
        "none" => "",
        other => other,
    };
    let mut told = json!({
        "v": "2", "ps": name, "add": server.host.to_string(), "port": server.port.to_string(),
        "id": id, "aid": "0", "scy": get("encryption"), "net": get("type"), "type": kind,
        "host": host, "path": path, "tls": security, "sni": get("sni"), "alpn": get("alpn"),
        "fp": get("fp"), "pbk": get("pbk"), "sid": get("sid"),
    });
    // Not every program knows these; they are called as in the other links.
    for key in ["spx", "pqv", "pcs", "vcn", "ech", "extra"] {
        let value = get(key);
        if !value.is_empty() {
            told[key] = json!(value);
        }
    }
    format!("vmess://{}", STANDARD.encode(told.to_string()))
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a broken helper must fail its test")]
mod tests {
    use super::*;
    use crate::route::{Line, Protocol, parse_line};

    const ID: &str = "0c5a4c8e-2f6b-4d3a-9e1f-7a8b9c0d1e2f";
    const PBK: &str = "jNXHt1yRo0vDuchQlIP6Z0ZvjT3KtzVI-T4E7RoLJS0";

    fn read(link: &str) -> (Option<String>, Server, ServerKeys) {
        match parse_line(link, &Protocol::Unknown) {
            Line::Other(Listed {
                name,
                way: Way::Xray(server),
                password,
            }) => (name, *server, ServerKeys::read(password.expose())),
            other => panic!("{link}: {other:?}"),
        }
    }

    fn problem(link: &str) -> LineProblem {
        match parse_line(link, &Protocol::Unknown) {
            Line::Bad(problem) => problem,
            other => panic!("{link}: {other:?}"),
        }
    }

    #[test]
    fn a_link_of_vless_with_reality_is_read_whole() {
        let link = format!(
            "vless://{ID}@198.51.100.7:443?encryption=none&flow=xtls-rprx-vision&security=reality\
             &sni=www.example.com&fp=chrome&pbk={PBK}&sid=6ba85179e30d4fc2&type=tcp#NL-Reality"
        );
        let (name, server, keys) = read(&link);
        assert_eq!(name.as_deref(), Some("NL-Reality"));
        assert_eq!(server.address(), "198.51.100.7:443");
        assert_eq!(keys.main.expose(), ID);
        let vless = Speech::Vless {
            vision: true,
            encryption: None,
        };
        assert_eq!(server.speech, vless);
        assert!(matches!(
            &server.cover,
            Cover::Reality { name, public_key, short_id, .. }
                if name == "www.example.com" && public_key == PBK && short_id.len() == 16
        ));
        // Nothing of the secret is among the things that are shown.
        assert!(!serde_json::to_string(&server).unwrap().contains(ID));
        assert!(!format!("{keys:?}").contains(ID));
    }

    #[test]
    fn a_link_reads_back_as_the_same_server() {
        for link in [
            format!(
                "vless://{ID}@cdn.example.com:443?security=tls&type=ws&path=%2Fws&host=a.example#WS"
            ),
            format!(
                "vless://{ID}@[2001:db8::7]:8443?security=tls&type=grpc&serviceName=s&mode=multi#G"
            ),
            format!(
                "vless://{ID}@h.example:443?security=reality&pbk={PBK}&type=xhttp&path=%2Fx\
                 &mode=auto&extra=%7B%22xmux%22%3A%7B%22maxConcurrency%22%3A3%7D%7D#X"
            ),
            format!("vmess://{ID}@h.example:80?encryption=zero&type=httpupgrade&path=%2Fa#V"),
            format!(
                "vmess://{ID}@h.example:443?security=tls&type=xhttp&mode=auto&pcs={}&ech=AEX%2B\
                 &extra=%7B%22noSSEHeader%22%3Atrue%7D#P",
                "ab".repeat(32)
            ),
            format!(
                "vmess://{ID}@h.example:443?security=reality&pbk={PBK}&sid=6ba8&spx=%2Fa&pqv=b#R"
            ),
            "trojan://s3%20cret@h.example:443?alpn=h2%2Chttp%2F1.1&fp=firefox#%D0%94%D0%BE%D0%BC"
                .into(),
            "hysteria2://a%3Ab@h.example:443,20000-30000/?obfs=salamander&obfs-password=m&up=50#H"
                .into(),
            "hysteria2://a@h.example:443?mport=20000-30000#M".into(),
            format!(
                "trojan://a@h.example:443?sni=b.example&vcn=c.example,d.example&allowInsecure=1\
                 &pcs={},{}#C",
                "AB:".repeat(31) + "AB",
                "cd".repeat(32)
            ),
            format!(
                "hy2://s@h.example?insecure=1&pinSHA256={}#P",
                "AB:".repeat(31) + "AB"
            ),
        ] {
            let (name, server, keys) = read(&link);
            let again = write(name.as_deref().unwrap(), &server, Some(&keys));
            assert_eq!(read(&again), (name, server, keys), "{link} and {again}");
        }
    }

    #[test]
    fn a_speed_is_told_in_any_unit() {
        for (told, wanted) in [
            ("100", Some(100)),
            ("100%20mbps", Some(100)),
            ("50Mbps", Some(50)),
            ("1%20Gbps", Some(1000)),
            ("20%20mb", Some(20)),
            ("20%20MBps", Some(160)),
            ("300%20kbps", Some(1)),
            ("8000000%20bps", Some(8)),
            ("0", None),
            ("fast", None),
            ("5%20parsecs", None),
            ("", None),
        ] {
            let (_, server, _) = read(&format!("hy2://a@h.example?up={told}"));
            let up = match server.speech {
                Speech::Hysteria2 { up, .. } => up,
                _ => None,
            };
            assert_eq!(up, wanted, "{told}");
        }
    }

    #[test]
    fn a_server_without_a_cover_is_only_for_the_home_network() {
        for host in ["192.168.1.2", "127.0.0.1", "nas.local"] {
            let (_, server, _) = read(&format!("vless://{ID}@{host}:80?security=none"));
            assert!(!server.is_open(), "{host}");
        }
        let encrypted = "encryption=mlkem768x25519plus.native.1rtt.a&flow=xtls-rprx-vision";
        let (_, server, _) = read(&format!("vless://{ID}@h.example:443?{encrypted}"));
        assert!(!server.is_open());
        // VMess has a cipher of its own.
        assert!(!read(&format!("vmess://{ID}@h.example:80")).1.is_open());
    }

    #[test]
    fn a_mask_the_server_has_to_wear_is_not_passed_over() {
        let masked = |masks: Value| {
            let masks = utf8_percent_encode(&masks.to_string(), ESCAPED).to_string();
            read(&format!("hy2://a@h.example:443?fm={masks}"))
        };
        let hop = json!({ "type": "udphop", "settings": { "remotePorts": "5000-6000" } });
        let salamander = json!({ "type": "salamander", "settings": { "password": "m4sk" } });
        let noise = json!({ "type": "noise" });
        let worn = masked(json!({ "udp": [noise, salamander, hop] }));
        let wanted = read("hy2://a@h.example:5000-6000?obfs=salamander&obfs-password=m4sk");
        assert_eq!(worn, wanted);
        // Xray counts in bits.
        let speeds = json!({ "brutalUp": 50_000_000, "brutalDown": "100 mbps" });
        assert_eq!(
            masked(json!({ "quicParams": speeds })),
            read("hy2://a@h.example:443?up=50&down=100")
        );
        // The other end does not notice these two.
        let fragment = "%7B%22tcp%22%3A%5B%7B%22type%22%3A%22fragment%22%7D%5D%7D";
        let link = format!("vless://{ID}@h.example:443?security=tls");
        assert_eq!(read(&format!("{link}&fm={fragment}")), read(&link));
    }

    #[test]
    fn a_link_of_v2rayn_is_json_in_base64() {
        let told = json!({
            "v": "2", "ps": "DE-ws", "add": "198.51.100.8", "port": 443, "id": ID, "aid": "0",
            "scy": "auto", "net": "ws", "type": "none", "host": "vm.example.com", "path": "/vm",
            "tls": "tls", "sni": ""
        });
        let (name, server, keys) = read(&format!("vmess://{}", STANDARD.encode(told.to_string())));
        assert_eq!(name.as_deref(), Some("DE-ws"));
        assert_eq!(
            (server.address().as_str(), keys.main.expose()),
            ("198.51.100.8:443", ID)
        );
        // The name others see is the site it pretends to be.
        assert!(matches!(&server.cover, Cover::Tls { name, .. } if name == "vm.example.com"));
    }

    #[test]
    fn a_link_without_a_password_asks_for_one() {
        let (_, server, keys) =
            read("hy2://s3cret@h.example:443?obfs=salamander&obfs-password=m4sk");
        let open = write("a", &server, None);
        assert!(!open.contains("s3cret") && !open.contains("m4sk"), "{open}");
        assert_eq!(keys.write().expose(), "s3cret\nm4sk");
    }

    #[test]
    fn a_bad_link_tells_what_is_wrong() {
        let server = |reason| LineProblem::Server { reason };
        let carrier = |name: &str| LineProblem::Carrier { name: name.into() };
        for (link, wanted) in [
            (
                format!("vless://{ID}@h.example:443?type=kcp"),
                carrier("kcp"),
            ),
            (
                format!("vless://{ID}@h.example:443?headerType=http"),
                carrier("http"),
            ),
            ("vless://@h.example:443".into(), server(ServerProblem::Key)),
            (
                format!("vless://{ID}@h.example:443?security=reality"),
                server(ServerProblem::Key),
            ),
            (
                format!("vless://{ID}@h.example:443?flow=xtls-rprx-vision"),
                server(ServerProblem::Settings),
            ),
            (
                format!("vless://{ID}@cdn.example.com:80?encryption=none&security=none&type=ws"),
                server(ServerProblem::Open),
            ),
            (
                "trojan://a@h.example:443?pcs=abab".into(),
                server(ServerProblem::Settings),
            ),
            (
                format!(
                    "vless://{ID}@h.example:443?security=tls&fm=%7B%22tcp%22%3A%5B%7B%22type%22%3A%22sudoku%22%7D%5D%7D"
                ),
                carrier("sudoku"),
            ),
            (
                format!("vless://{ID}@h.example:443?security=reality&pbk={PBK}&type=ws"),
                server(ServerProblem::Settings),
            ),
            (
                "trojan://a@h.example:443?security=none".into(),
                server(ServerProblem::Settings),
            ),
            (
                "trojan://a@h.example:443?allowInsecure=1".into(),
                server(ServerProblem::Insecure),
            ),
            (
                "hy2://a@h.example:443,9-5".into(),
                server(ServerProblem::Settings),
            ),
            (
                "hy2://a@h.example:443?obfs=salamander".into(),
                server(ServerProblem::Key),
            ),
            ("hysteria2://h.example:443".into(), LineProblem::Form),
            (
                format!("vless://{ID}@h.example:0"),
                LineProblem::Port { text: "0".into() },
            ),
            (
                format!(
                    "vmess://{}",
                    STANDARD.encode(json!({"add":"a.b","port":1,"id":ID,"aid":64}).to_string())
                ),
                server(ServerProblem::Old),
            ),
            (
                "tuic://a:b@h.example:443".into(),
                LineProblem::Scheme {
                    scheme: "tuic".into(),
                },
            ),
        ] {
            assert_eq!(problem(&link), wanted, "{link}");
        }
    }

    #[test]
    fn a_link_cannot_make_xray_write_files() {
        let extra = json!({
            "xmux": { "maxConnections": 1 },
            "downloadSettings": {
                "address": "b.example",
                "tlsSettings": { "MasterKeyLog": "C:/keys.txt", "serverName": "b.example",
                                 "certificates": [{ "certificateFile": "C:/a" }] },
                "sockopt": { "interface": "eth0" }
            }
        });
        let extra = utf8_percent_encode(&extra.to_string(), ESCAPED).to_string();
        let (_, server, _) = read(&format!(
            "vless://{ID}@h.example:443?security=tls&type=xhttp&extra={extra}"
        ));
        let wanted = json!({
            "xmux": { "maxConnections": 1 },
            "downloadSettings": {
                "address": "b.example", "tlsSettings": { "serverName": "b.example" }
            }
        });
        assert!(
            matches!(&server.carrier, Carrier::Xhttp { extra, .. } if json!(extra) == wanted),
            "{server:?}"
        );
    }
}
