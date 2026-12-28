//! Files of other programs (03 §9.5, §9.6): Clash and mihomo, sing-box, Xray, the keys of
//! `AmneziaVPN`, and lists hidden in base64. Every entry is turned into what a link or a file
//! of `WireGuard` would tell, so the same rules judge all of them.

use std::cell::Cell;
use std::collections::HashSet;
use std::fmt::{self, Write as _};
use std::io::Read as _;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use flate2::read::ZlibDecoder;
use serde::de::{DeserializeSeed, Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize as _, Deserializer};
use serde_json::{Map, Value};

use super::list::{from_base64, proxy};
use super::xray::link::{Params, carrier_problem, cover_of_bare, server};
use super::{Cipher, Conf, Line, LineProblem, Listed, Protocol, Way, parse_conf, parse_list};
use crate::profile::RouteName;

/// What a file of Clash may unfold into: two letters can stand there for megabytes. The
/// longest honest ones, with a block of settings repeated in every proxy, need less.
const LARGEST_FILE: usize = 64 << 20;
/// A key of `AmneziaVPN` unpacks into no more than this.
const LARGEST_KEY: u64 = 4 << 20;
/// Settings pack into a few times less. What packs into so much less is no key, and one list may
/// hold thousands of them.
const TIGHTEST: u64 = 32;
/// Who is asked for the key of ECH when a file leaves it to the program.
const ECH_FROM: &str = "https://1.1.1.1/dns-query";
/// Parts of a file that are no servers.
const NO_SERVERS: [&str; 10] = [
    "selector",
    "urltest",
    "direct",
    "block",
    "dns",
    "freedom",
    "blackhole",
    "loopback",
    "pass",
    "reject",
];

/// What only Clash can put around a server.
const COVERS_OF_CLASH: [&str; 4] = [
    "shadow-tls-opts",
    "restls-opts",
    "jls-opts",
    "tlsmirror-opts",
];

type Read = Result<Listed, LineProblem>;

/// Every server of a text in any form, a file or a plain list, with its number from one.
/// `None`: there are more than `most`. `kind` is the protocol of the proxies that do not name
/// one.
#[must_use]
pub fn parse_any(text: &str, kind: &Protocol, most: usize) -> Option<Vec<(usize, Line)>> {
    let one_more = most + 1;
    let lines = parse_config(text, kind, one_more)
        .unwrap_or_else(|| parse_list(text, kind).take(one_more).collect());
    (lines.len() <= most).then_some(lines)
}

/// The first `most` servers of the file. `None`: the text is a plain list.
fn parse_config(text: &str, kind: &Protocol, most: usize) -> Option<Vec<(usize, Line)>> {
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let entries: Vec<Read> = if text.starts_with(['{', '[']) {
        from_json(&serde_json::from_str(text).ok()?, most)?
    } else if text.lines().any(|line| line.starts_with("proxies:")) {
        let file = of_clash(text)?;
        servers(Told(&file).rows("proxies"), clash_entry)
            .take(most)
            .collect()
    } else {
        let list: String = text.split_whitespace().collect();
        let list = from_base64(&list).filter(|list| list.contains("://"))?;
        return Some(parse_list(&list, kind).take(most).collect());
    };
    let lines = entries
        .into_iter()
        .map(|read| read.map_or_else(Line::Bad, Line::Other));
    Some(
        lines
            .enumerate()
            .map(|(index, line)| (index + 1, line))
            .collect(),
    )
}

/// Every server among the entries of a file. `read` gets an entry with its kind.
fn servers<'a>(
    entries: Vec<Told<'a>>,
    read: impl Fn(Told<'a>, &str) -> Read,
) -> impl Iterator<Item = Read> {
    let straight = Straight::of(&entries);
    entries.into_iter().filter_map(move |entry| {
        let kind = kind(entry);
        (!NO_SERVERS.contains(&kind.as_str()))
            .then(|| straight.check(entry).and_then(|()| read(entry, &kind)))
    })
}

/// The proxies of a file of Clash, with nothing around them.
fn of_clash(text: &str) -> Option<Map<String, Value>> {
    let read = |form| {
        let left = Cell::new(LARGEST_FILE);
        let reader = Reader { form, left: &left };
        let file = reader.deserialize(serde_yaml_ng::Deserializer::from_str(text));
        file.ok()
    };
    let form = read(Form::File)?;
    let mut file = read(Form::Known(&form))?;
    merge(&mut file);
    let Value::Object(file) = file else {
        return None;
    };
    let is_list = match file.get("proxies") {
        None | Some(Value::Null) => true,
        Some(proxies) => proxies
            .as_array()
            .is_some_and(|rows| rows.iter().all(Value::is_object)),
    };
    is_list.then_some(file)
}

/// Under `<<` stand blocks of settings written elsewhere. What a proxy says itself goes first.
fn merge(value: &mut Value) {
    match value {
        Value::Array(rows) => rows.iter_mut().for_each(merge),
        Value::Object(settings) => {
            let blocks = match settings.remove("<<") {
                Some(Value::Array(blocks)) => blocks,
                block => block.into_iter().collect(),
            };
            for mut block in blocks {
                merge(&mut block);
                if let Value::Object(block) = block {
                    for (key, value) in block {
                        settings.entry(key).or_insert(value);
                    }
                }
            }
            settings.values_mut().for_each(merge);
        }
        _ => {}
    }
}

/// What is known of a value before it is read.
#[derive(Clone, Copy)]
enum Form<'a> {
    /// The whole file: only its proxies are wanted.
    File,
    Unknown,
    /// As it was found by the first reading. `Null` is passed over.
    Known(&'a Value),
}

impl Form<'_> {
    fn of_key(self, key: &str) -> Self {
        match self {
            Self::File if key == "proxies" => Self::Unknown,
            Self::File => Self::Known(&Value::Null),
            Self::Unknown => Self::Unknown,
            Self::Known(form) => Self::Known(&form[key]),
        }
    }

    fn of_place(self, place: usize) -> Self {
        match self {
            Self::Known(form) => Self::Known(&form[place]),
            other => other,
        }
    }
}

/// Reads a file twice. The first reading tells the texts from the rows; the second takes every
/// text as it is written: `6e10` may be a short id and `1.10` a password, but YAML makes numbers
/// of them.
#[derive(Clone, Copy)]
struct Reader<'a> {
    form: Form<'a>,
    /// How many bytes the file may still unfold into.
    left: &'a Cell<usize>,
}

impl Reader<'_> {
    fn take<E: Error>(self, bytes: usize) -> Result<(), E> {
        let left = self.left.get().checked_sub(bytes);
        self.left
            .set(left.ok_or_else(|| E::custom("it unfolds into too much"))?);
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for Reader<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, from: D) -> Result<Value, D::Error> {
        self.take(size_of::<Value>())?;
        match self.form {
            Form::Unknown => from.deserialize_any(self),
            Form::File | Form::Known(Value::Object(_)) => from.deserialize_map(self),
            Form::Known(Value::Array(_)) => from.deserialize_seq(self),
            Form::Known(Value::Null) => IgnoredAny::deserialize(from).map(|_| Value::Null),
            Form::Known(Value::Bool(_) | Value::Number(_) | Value::String(_)) => {
                from.deserialize_str(self)
            }
        }
    }
}

/// Some text, whatever YAML takes it for.
const TEXT: Value = Value::String(String::new());

impl<'de> Visitor<'de> for Reader<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a file of Clash")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, _: bool) -> Result<Value, E> {
        Ok(TEXT)
    }

    fn visit_i64<E>(self, _: i64) -> Result<Value, E> {
        Ok(TEXT)
    }

    fn visit_u64<E>(self, _: u64) -> Result<Value, E> {
        Ok(TEXT)
    }

    fn visit_i128<E>(self, _: i128) -> Result<Value, E> {
        Ok(TEXT)
    }

    fn visit_u128<E>(self, _: u128) -> Result<Value, E> {
        Ok(TEXT)
    }

    fn visit_f64<E>(self, _: f64) -> Result<Value, E> {
        Ok(TEXT)
    }

    fn visit_str<E: Error>(self, text: &str) -> Result<Value, E> {
        self.take(text.len())?;
        Ok(text.into())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut read = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            self.take(key.len())?;
            let form = self.form.of_key(&key);
            let value = map.next_value_seed(Reader { form, ..self })?;
            read.insert(key, value);
        }
        Ok(read.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut read = Vec::new();
        let next = |place| Reader {
            form: self.form.of_place(place),
            ..self
        };
        while let Some(value) = seq.next_element_seed(next(read.len()))? {
            read.push(value);
        }
        Ok(read.into())
    }
}

/// An entry of a file. What is missing is empty.
#[derive(Clone, Copy)]
struct Told<'a>(&'a Map<String, Value>);

impl<'a> Told<'a> {
    fn value(self, path: &str) -> Option<&'a Value> {
        let mut keys = path.split('.');
        let first = self.0.get(keys.next()?)?;
        keys.try_fold(first, |value, key| match value {
            // `users.0`: the first of a row.
            Value::Array(items) => items.get(key.parse::<usize>().ok()?),
            other => other.get(key),
        })
    }

    /// The first of these places where something is told. A row is joined with commas.
    fn text(self, paths: &[&str]) -> String {
        fn text(value: &Value) -> String {
            match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                Value::Bool(is) => is.to_string(),
                Value::Array(items) => items.iter().map(text).collect::<Vec<_>>().join(","),
                Value::Null | Value::Object(_) => String::new(),
            }
        }
        let mut texts = paths.iter().filter_map(|path| self.value(path).map(text));
        texts.find(|text| !text.is_empty()).unwrap_or_default()
    }

    fn is(self, path: &str) -> bool {
        self.text(&[path]).eq_ignore_ascii_case("true")
    }

    fn has(self, path: &str) -> bool {
        self.value(path).is_some()
    }

    /// Cut at once: every server of the file may bear the name of the file.
    fn name(self, paths: &[&str]) -> Option<String> {
        RouteName::shortened(self.text(paths).trim()).map(String::from)
    }

    fn rows(self, path: &str) -> Vec<Told<'a>> {
        let rows = self.value(path).and_then(Value::as_array);
        let rows = rows.into_iter().flatten();
        rows.filter_map(Value::as_object).map(Told).collect()
    }

    /// `host:port`, whatever the host is.
    fn address(self, host: &[&str], port: &[&str]) -> String {
        let (host, port) = (self.text(host), self.text(port));
        if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        }
    }

    fn params(self, pairs: &[(&str, &[&str])]) -> Params {
        let mut params = Params::default();
        for (key, paths) in pairs {
            params.put(key, self.text(paths));
        }
        params
    }
}

/// What an entry is. Only Xray calls it a protocol.
fn kind(entry: Told<'_>) -> String {
    entry.text(&["protocol", "type"])
}

/// Which other entry of its file a server is reached through.
fn front(entry: Told<'_>) -> String {
    entry.text(&[
        "dialer-proxy",
        "detour",
        "streamSettings.sockopt.dialerProxy",
        "proxySettings.tag",
    ])
}

/// The entries of a file that only lead straight on: a server behind one of them is reached from
/// this computer all the same.
struct Straight(HashSet<String>);

impl Straight {
    fn of(entries: &[Told<'_>]) -> Self {
        let straight = entries.iter().filter(|entry| {
            // One with another address in it leads there and not to the server.
            let elsewhere = entry.text(&["settings.redirect", "override_address"]);
            ["direct", "freedom"].contains(&kind(**entry).as_str())
                && front(**entry).is_empty()
                && elsewhere.is_empty()
        });
        let names = straight.map(|entry| entry.text(&["tag", "name"]));
        // Clash knows this one without being told.
        Self(names.chain(["DIRECT".to_owned()]).collect())
    }

    /// Behind any other one a server is not to see this computer.
    fn check(&self, entry: Told<'_>) -> Result<(), LineProblem> {
        let front = front(entry);
        if front.is_empty() || self.0.contains(&front) {
            return Ok(());
        }
        Err(LineProblem::Behind {
            name: front.chars().take(40).collect(),
        })
    }
}

/// The key of ECH as Xray takes it: in base64, or where to ask for it. `name`: whose key it is
/// when it is not that of the site in the certificate.
fn ech(told: Told<'_>, [is_on, key, name]: [&str; 3]) -> String {
    if !told.is(is_on) {
        return String::new();
    }
    let (key, name) = (told.text(&[key]), told.text(&[name]));
    // sing-box has it between the lines of a PEM file.
    let lines = key.split([',', '\n']).map(str::trim);
    let key: String = lines.filter(|line| !line.starts_with("-----")).collect();
    match (key.as_str(), name.as_str()) {
        ("", "") => ECH_FROM.to_owned(),
        ("", name) => format!("{name}+{ECH_FROM}"),
        _ => key,
    }
}

fn unknown(kind: &str) -> LineProblem {
    LineProblem::Scheme {
        scheme: kind.chars().take(20).collect(),
    }
}

/// A proxy of one of the old kinds.
fn plain(protocol: &Protocol, address: &str, user: (&str, &str), name: Option<String>) -> Read {
    let mut listed: Listed = proxy(address, user.0, user.1, protocol)?.into();
    listed.name = name;
    Ok(listed)
}

fn shadowsocks(method: &str, address: &str, password: &str, name: Option<String>) -> Read {
    let cipher = Cipher::from_name(method).ok_or_else(|| LineProblem::Cipher {
        name: method.chars().take(40).collect(),
    })?;
    plain(
        &Protocol::Shadowsocks { cipher },
        address,
        ("", password),
        name,
    )
}

/// A proxy inside TLS. It is known by the name of its site and by nothing else, so the `marks` a
/// file knows its certificate by would be lost.
fn https(
    told: Told<'_>,
    name: &str,
    insecure: &str,
    marks: &[&str],
) -> Result<Protocol, LineProblem> {
    if !told.text(marks).is_empty() {
        return Err(unknown("HTTPS fingerprint"));
    }
    Ok(Protocol::Https {
        server_name: told.text(&[name]).parse().ok(),
        insecure: told.is(insecure),
    })
}

fn clash_entry(told: Told<'_>, kind: &str) -> Read {
    let name = told.name(&["name"]);
    let address = told.address(&["server"], &["port"]);
    let (login, password) = (told.text(&["username"]), told.text(&["password"]));
    let user = (login.as_str(), password.as_str());
    match kind {
        "http" if told.is("tls") => {
            let marks = ["fingerprint", "name-cert-verify"];
            let protocol = https(told, "sni", "skip-cert-verify", &marks)?;
            plain(&protocol, &address, user, name)
        }
        "http" => plain(&Protocol::Http, &address, user, name),
        "socks5" if told.is("tls") => Err(unknown("SOCKS5 TLS")),
        "socks5" => plain(&Protocol::Socks5, &address, user, name),
        "ss" if told.has("plugin") => Err(LineProblem::Plugin),
        "ss" => shadowsocks(&told.text(&["cipher"]), &address, &password, name),
        "vless" | "vmess" | "trojan" | "hysteria2" | "hy2" => {
            let mut params = told.params(&[
                ("sni", &["servername", "sni"]),
                ("fp", &["client-fingerprint"]),
                ("alpn", &["alpn"]),
                ("insecure", &["skip-cert-verify"]),
                ("vcn", &["name-cert-verify"]),
                ("pcs", &["fingerprint"]),
                ("flow", &["flow"]),
                ("encryption", &["encryption", "cipher"]),
                ("aid", &["alterId"]),
                ("pbk", &["reality-opts.public-key"]),
                ("sid", &["reality-opts.short-id"]),
                ("type", &["network"]),
                ("path", &["ws-opts.path", "xhttp-opts.path"]),
                ("host", &["ws-opts.headers.Host", "xhttp-opts.host"]),
                ("mode", &["xhttp-opts.mode"]),
                ("serviceName", &["grpc-opts.grpc-service-name"]),
                ("obfs", &["obfs"]),
                ("obfs-password", &["obfs-password"]),
                ("up", &["up"]),
                ("down", &["down"]),
            ]);
            if told.has("reality-opts") {
                params.put("security", "reality");
            } else if told.is("tls") {
                params.put("security", "tls");
            }
            if told.is("ws-opts.v2ray-http-upgrade") {
                params.put("type", "httpupgrade");
            }
            let key = [
                "ech-opts.enable",
                "ech-opts.config",
                "ech-opts.query-server-name",
            ];
            params.put("ech", ech(told, key));
            let strange = COVERS_OF_CLASH.into_iter().find(|cover| told.has(cover));
            let strange = strange.or(told.is("ss-opts.enabled").then_some("ss-opts"));
            if let Some(cover) = strange {
                return Err(carrier_problem(cover));
            }
            if let Some(Value::Object(settings)) = told.value("xhttp-opts") {
                params.put("extra", xhttp_of_clash(settings)?);
            }
            let ports = told.text(&["ports"]);
            let address = if ports.is_empty() {
                address
            } else {
                told.address(&["server"], &["ports"]).replace('/', ",")
            };
            let secret = told.text(&["uuid", "password"]);
            server(kind, &address, &secret, params, name)
        }
        "wireguard" => {
            let mut file = File::new(told, &["private-key"], &["ip"], &["ipv6"]);
            if let Some(Value::Object(mask)) = told.value("amnezia-wg-option") {
                file.mask(mask);
            }
            let peers = told.rows("peers");
            for peer in if peers.is_empty() { vec![told] } else { peers } {
                file.peer(
                    peer,
                    &["public-key"],
                    &["pre-shared-key"],
                    &peer.address(&["server"], &["port"]),
                    &["allowed-ips"],
                    &["persistent-keepalive"],
                );
            }
            file.read(name)
        }
        other => Err(unknown(other)),
    }
}

/// The settings of XHTTP as a link has them. Clash writes the same names with dashes, but for a few.
fn xhttp_of_clash(told: &Map<String, Value>) -> Result<String, LineProblem> {
    fn renamed(told: &Map<String, Value>) -> Map<String, Value> {
        let settings = told.iter().map(|(key, value)| {
            let key = match key.as_str() {
                "reuse-settings" => "xmux".to_owned(),
                "session-placement" => "sessionIDPlacement".to_owned(),
                "session-key" => "sessionIDKey".to_owned(),
                "session-table" => "sessionIDTable".to_owned(),
                "session-length" => "sessionIDLength".to_owned(),
                other => other.replace('-', ""),
            };
            let value = match value {
                // The names of headers are up to the server.
                Value::Object(_) if key == "headers" => value.clone(),
                Value::Object(settings) => renamed(settings).into(),
                // Everything in a file of Clash is read as a text.
                Value::String(text) => match text.to_ascii_lowercase().as_str() {
                    is @ ("true" | "false") => (is == "true").into(),
                    text if key == "hkeepaliveperiod" => text.parse::<i64>().unwrap_or(0).into(),
                    _ => value.clone(),
                },
                _ => value.clone(),
            };
            (key, value)
        });
        settings.collect()
    }
    // The answers would come from another server.
    if told.contains_key("download-settings") {
        return Err(carrier_problem("download-settings"));
    }
    Ok(extra_of(&renamed(told)))
}

/// All but what a link has names for.
fn extra_of(settings: &Map<String, Value>) -> String {
    let is_extra = |key: &String| !["path", "host", "mode"].contains(&key.as_str());
    let extra = settings.iter().filter(|(key, _)| is_extra(key));
    let extra: Map<_, _> = extra
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    Value::Object(extra).to_string()
}

/// The first `most` servers. `None`: not one of the files we know.
fn from_json(json: &Value, most: usize) -> Option<Vec<Read>> {
    let files: Vec<Told<'_>> = match json {
        Value::Object(file) => vec![Told(file)],
        // A subscription may bring a file for every server.
        Value::Array(files) => files
            .iter()
            .filter_map(Value::as_object)
            .map(Told)
            .collect(),
        _ => return None,
    };
    if !files
        .iter()
        .any(|file| file.has("outbounds") || file.has("endpoints"))
    {
        return None;
    }
    let servers = files.into_iter().flat_map(|file| {
        let title = file.name(&["remarks"]);
        let entries = [file.rows("outbounds"), file.rows("endpoints")].concat();
        servers(entries, move |entry, kind| {
            if entry.has("protocol") {
                xray_entry(entry, kind, title.clone())
            } else {
                sing_box_entry(entry, kind)
            }
        })
    });
    Some(servers.take(most).collect())
}

/// The fingerprints of certificates that sing-box has in base64, in the digits all others use.
fn pins(told: &str) -> String {
    let pins = told.split(',').map(|pin| {
        // What is no fingerprint is refused like any other.
        let Ok(bytes) = STANDARD.decode(pin.trim()) else {
            return pin.to_owned();
        };
        bytes.iter().fold(String::new(), |mut digits, byte| {
            // Writing into a String cannot fail.
            let _ = write!(digits, "{byte:02x}");
            digits
        })
    });
    pins.collect::<Vec<_>>().join(",")
}

fn sing_box_entry(told: Told<'_>, kind: &str) -> Read {
    let name = told.name(&["tag"]);
    let address = told.address(&["server"], &["server_port"]);
    let (login, password) = (told.text(&["username"]), told.text(&["password"]));
    let user = (login.as_str(), password.as_str());
    let is_covered = told.is("tls.enabled");
    match kind {
        "http" if is_covered => {
            let marks = [
                "tls.certificate_sha256",
                "tls.certificate_public_key_sha256",
            ];
            let protocol = https(told, "tls.server_name", "tls.insecure", &marks)?;
            plain(&protocol, &address, user, name)
        }
        "http" => plain(&Protocol::Http, &address, user, name),
        "socks" => {
            let protocol = match told.text(&["version"]).as_str() {
                "4" | "4a" => Protocol::Socks4,
                _ => Protocol::Socks5,
            };
            plain(&protocol, &address, user, name)
        }
        "shadowsocks" if !told.text(&["plugin"]).is_empty() => Err(LineProblem::Plugin),
        "shadowsocks" => shadowsocks(&told.text(&["method"]), &address, &password, name),
        "vless" | "vmess" | "trojan" | "hysteria2" => {
            let mut params = told.params(&[
                ("sni", &["tls.server_name"]),
                ("fp", &["tls.utls.fingerprint"]),
                ("alpn", &["tls.alpn"]),
                ("insecure", &["tls.insecure"]),
                ("flow", &["flow"]),
                ("encryption", &["security"]),
                ("aid", &["alter_id"]),
                ("pbk", &["tls.reality.public_key"]),
                ("sid", &["tls.reality.short_id"]),
                ("type", &["transport.type"]),
                ("path", &["transport.path"]),
                ("host", &["transport.headers.Host", "transport.host"]),
                ("serviceName", &["transport.service_name"]),
                ("obfs", &["obfs.type"]),
                ("obfs-password", &["obfs.password"]),
                ("up", &["up_mbps"]),
                ("down", &["down_mbps"]),
            ]);
            if told.is("tls.reality.enabled") {
                params.put("security", "reality");
            } else {
                params.put("security", if is_covered { "tls" } else { "none" });
            }
            params.put("pcs", pins(&told.text(&["tls.certificate_sha256"])));
            let key = [
                "tls.ech.enabled",
                "tls.ech.config",
                "tls.ech.query_server_name",
            ];
            params.put("ech", ech(told, key));
            let address = if told.has("server_ports") {
                let ports = told.text(&["server_ports"]).replace(':', "-");
                format!("{}{ports}", told.address(&["server"], &[]))
            } else {
                address
            };
            let secret = told.text(&["uuid", "password"]);
            server(kind, &address, &secret, params, name)
        }
        "wireguard" => {
            let own = &["address", "local_address"];
            let mut file = File::new(told, &["private_key"], own, &[]);
            let peers = told.rows("peers");
            for peer in if peers.is_empty() { vec![told] } else { peers } {
                file.peer(
                    peer,
                    &["public_key", "peer_public_key"],
                    &["pre_shared_key"],
                    &if peer.has("port") {
                        peer.address(&["address"], &["port"])
                    } else {
                        peer.address(&["server"], &["server_port"])
                    },
                    &["allowed_ips"],
                    &["persistent_keepalive_interval"],
                );
            }
            file.read(name)
        }
        other => Err(unknown(other)),
    }
}

/// `title`: the name of the whole file. The entries are called `proxy` as a rule.
fn xray_entry(told: Told<'_>, kind: &str, title: Option<String>) -> Read {
    let name = title.or_else(|| told.name(&["tag"]).filter(|tag| tag != "proxy"));
    let address = told.address(
        &[
            "settings.vnext.0.address",
            "settings.servers.0.address",
            "settings.address",
        ],
        &[
            "settings.vnext.0.port",
            "settings.servers.0.port",
            "settings.port",
        ],
    );
    let password = told.text(&["settings.servers.0.password", "settings.password"]);
    match kind {
        "http" | "socks" => {
            let login = told.text(&["settings.servers.0.users.0.user", "settings.user"]);
            let password = told.text(&["settings.servers.0.users.0.pass", "settings.pass"]);
            let protocol = match (kind, cover_of_bare(&mut stream(told))?) {
                ("http", "") => Protocol::Http,
                ("http", "tls") => https(
                    told,
                    "streamSettings.tlsSettings.serverName",
                    "streamSettings.tlsSettings.allowInsecure",
                    &[
                        "streamSettings.tlsSettings.pinnedPeerCertSha256",
                        "streamSettings.tlsSettings.verifyPeerCertByName",
                    ],
                )?,
                (_, "") => Protocol::Socks5,
                (_, cover) => return Err(carrier_problem(cover)),
            };
            plain(&protocol, &address, (&login, &password), name)
        }
        "shadowsocks" => match cover_of_bare(&mut stream(told))? {
            "" => {
                let method = told.text(&["settings.servers.0.method", "settings.method"]);
                shadowsocks(&method, &address, &password, name)
            }
            cover => Err(carrier_problem(cover)),
        },
        "vless" | "vmess" | "trojan" => {
            let user = |key: &str| {
                let old = format!("settings.vnext.0.users.0.{key}");
                told.text(&[&old, &format!("settings.{key}")])
            };
            let mut params = stream(told);
            params.put("aid", told.text(&["settings.vnext.0.users.0.alterId"]));
            params.put("flow", user("flow"));
            params.put(
                "encryption",
                user(if kind == "vmess" {
                    "security"
                } else {
                    "encryption"
                }),
            );
            let id = user("id");
            let secret = if id.is_empty() { &password } else { &id };
            server(kind, &address, secret, params, name)
        }
        "hysteria" => {
            let secret = told.text(&["streamSettings.hysteriaSettings.auth"]);
            server("hysteria2", &address, &secret, stream(told), name)
        }
        "wireguard" => {
            let mut file = File::new(told, &["settings.secretKey"], &["settings.address"], &[]);
            for peer in told.rows("settings.peers") {
                file.peer(
                    peer,
                    &["publicKey"],
                    &["preSharedKey"],
                    &peer.text(&["endpoint"]),
                    &["allowedIPs"],
                    &["keepAlive"],
                );
            }
            file.read(name)
        }
        other => Err(unknown(other)),
    }
}

/// What a file of Xray tells of the way to a server, whatever is spoken there.
fn stream(told: Told<'_>) -> Params {
    let empty = Map::new();
    let stream = told.value("streamSettings").and_then(Value::as_object);
    let told = Told(stream.unwrap_or(&empty));
    let mut params = told.params(&[
        ("type", &["method", "network"]),
        (
            "headerType",
            &["rawSettings.header.type", "tcpSettings.header.type"],
        ),
        ("security", &["security"]),
        (
            "sni",
            &["realitySettings.serverName", "tlsSettings.serverName"],
        ),
        (
            "fp",
            &["realitySettings.fingerprint", "tlsSettings.fingerprint"],
        ),
        ("alpn", &["tlsSettings.alpn"]),
        ("insecure", &["tlsSettings.allowInsecure"]),
        ("ech", &["tlsSettings.echConfigList"]),
        ("vcn", &["tlsSettings.verifyPeerCertByName"]),
        ("pcs", &["tlsSettings.pinnedPeerCertSha256"]),
        (
            "pbk",
            &["realitySettings.publicKey", "realitySettings.password"],
        ),
        ("sid", &["realitySettings.shortId"]),
        ("spx", &["realitySettings.spiderX"]),
        ("pqv", &["realitySettings.mldsa65Verify"]),
        (
            "path",
            &[
                "wsSettings.path",
                "xhttpSettings.path",
                "splithttpSettings.path",
                "httpupgradeSettings.path",
            ],
        ),
        (
            "host",
            &[
                "wsSettings.host",
                "wsSettings.headers.Host",
                "xhttpSettings.host",
                "splithttpSettings.host",
                "httpupgradeSettings.host",
            ],
        ),
        ("mode", &["xhttpSettings.mode", "splithttpSettings.mode"]),
        ("serviceName", &["grpcSettings.serviceName"]),
        ("authority", &["grpcSettings.authority"]),
    ]);
    if told.is("grpcSettings.multiMode") {
        params.put("mode", "multi");
    }
    let mut xhttp = ["xhttpSettings", "splithttpSettings"].into_iter();
    if let Some(Value::Object(settings)) = xhttp.find_map(|key| told.value(key)) {
        // When there are such settings, Xray takes none of those beside them.
        let extra = match settings.get("extra") {
            Some(extra @ Value::Object(_)) => extra.to_string(),
            Some(_) => String::new(),
            None => extra_of(settings),
        };
        params.put("extra", extra);
    }
    if let Some(masks) = told.value("finalmask") {
        params.put("fm", masks.to_string());
    }
    params
}

/// A file of `WireGuard` put together out of the same things told in another way.
struct File(String);

impl File {
    fn new(told: Told<'_>, key: &[&str], own: &[&str], own_six: &[&str]) -> Self {
        let mut file = Self("[Interface]\n".to_owned());
        file.put("PrivateKey", &told.text(key));
        for own in [own, own_six] {
            file.put("Address", &told.text(own));
        }
        file.put("DNS", &told.text(&["dns", "settings.remoteDNS"]));
        file.put("MTU", &told.text(&["mtu", "settings.mtu"]));
        file
    }

    /// Nothing that is told can begin a line of its own.
    fn put(&mut self, key: &str, value: &str) {
        let is_line = |text: &str| !text.is_empty() && !text.contains(char::is_control);
        if is_line(key) && is_line(value) {
            self.0.extend([key, " = ", value, "\n"]);
        }
    }

    /// What is known of `AmneziaWG` judges the file. Settings that are off are no settings.
    fn mask(&mut self, told: &Map<String, Value>) {
        for key in told.keys() {
            let value = Told(told).text(&[key]);
            if !value.eq_ignore_ascii_case("false") {
                self.put(&key.replace('-', ""), &value);
            }
        }
    }

    fn peer(
        &mut self,
        told: Told<'_>,
        key: &[&str],
        shared: &[&str],
        endpoint: &str,
        allowed: &[&str],
        keepalive: &[&str],
    ) {
        self.0.push_str("[Peer]\n");
        self.put("PublicKey", &told.text(key));
        self.put("PresharedKey", &told.text(shared));
        self.put("Endpoint", endpoint);
        let allowed = told.text(allowed);
        // Without them the whole internet is meant.
        let everything = "0.0.0.0/0, ::/0";
        self.put(
            "AllowedIPs",
            if allowed.is_empty() {
                everything
            } else {
                &allowed
            },
        );
        self.put("PersistentKeepalive", &told.text(keepalive));
    }

    fn read(&self, name: Option<String>) -> Read {
        tunnel(&self.0, name)
    }
}

fn tunnel(file: &str, name: Option<String>) -> Read {
    let Conf { tunnel, keys } =
        parse_conf(file).map_err(|reason| LineProblem::Tunnel { reason })?;
    Ok(Listed {
        name,
        way: Way::Tunnel(tunnel),
        password: keys,
    })
}

/// A key of `AmneziaVPN`, without `vpn://`: JSON packed by Qt, in base64.
pub(super) fn amnezia(key: &str) -> Read {
    let bytes = URL_SAFE_NO_PAD.decode(key.trim().trim_end_matches('='));
    let bytes = bytes.map_err(|_| LineProblem::Form)?;
    let mut json = Vec::new();
    // Qt puts the length before what `zlib` has made. Older keys are not packed.
    if bytes.starts_with(b"{") {
        json = bytes;
    } else {
        let packed = bytes.get(4..).ok_or(LineProblem::Form)?;
        let most = LARGEST_KEY.min(packed.len() as u64 * TIGHTEST);
        let mut unpacked = ZlibDecoder::new(packed).take(most);
        unpacked
            .read_to_end(&mut json)
            .map_err(|_| LineProblem::Form)?;
    }
    let told: Map<String, Value> = serde_json::from_slice(&json).map_err(|_| LineProblem::Form)?;
    let told = Told(&told);
    let name = told.name(&["description"]);
    let mut other = None;
    for container in told.rows("containers") {
        for kind in ["awg", "wireguard", "xray"] {
            let settings = container.text(&[&format!("{kind}.last_config")]);
            let Ok(settings) = serde_json::from_str::<Value>(&settings) else {
                continue;
            };
            if kind == "xray" {
                let first = from_json(&settings, 1).unwrap_or_default().pop();
                return first
                    .unwrap_or(Err(LineProblem::Form))
                    .map(|listed| Listed { name, ..listed });
            }
            let file = settings["config"].as_str().unwrap_or_default();
            let file = file
                .replace("$PRIMARY_DNS", &told.text(&["dns1"]))
                .replace("$SECONDARY_DNS", &told.text(&["dns2"]));
            return tunnel(&file, name);
        }
        other = container.name(&["container"]).or(other);
    }
    // The key of a server with another protocol, or of a service that asks for more.
    Err(unknown(&other.unwrap_or_else(|| "vpn://".to_owned())))
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a broken helper must fail its test")]
mod tests {
    use std::io::Write as _;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use serde_json::json;

    use super::*;
    use crate::route::xray::{Carrier, Cover, Speech};

    const ID: &str = "0c5a4c8e-2f6b-4d3a-9e1f-7a8b9c0d1e2f";
    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    const PBK: &str = "jNXHt1yRo0vDuchQlIP6Z0ZvjT3KtzVI-T4E7RoLJS0";

    fn lines(text: &str) -> Vec<Line> {
        let lines = parse_config(text, &Protocol::Unknown, 100).unwrap();
        lines.into_iter().map(|(_, line)| line).collect()
    }

    /// `name, address, kind`, or what is wrong.
    fn told(line: &Line) -> String {
        let listed = match line {
            Line::Other(listed) => listed,
            Line::Bad(problem) => return format!("{problem:?}"),
            other => panic!("{other:?}"),
        };
        let name = listed.name.as_deref().unwrap_or("-");
        match &listed.way {
            Way::Proxy(proxy) => format!("{name}, {}, {:?}", proxy.address(), proxy.protocol),
            Way::Xray(server) => {
                let speech = match server.speech {
                    Speech::Vless { vision, .. } => format!("vless {vision}"),
                    Speech::Vmess { .. } => "vmess".to_owned(),
                    Speech::Trojan => "trojan".to_owned(),
                    Speech::Hysteria2 { ref ports, .. } => format!("hysteria2 {ports:?}"),
                };
                let cover = match server.cover {
                    Cover::None => "open",
                    Cover::Tls { .. } => "tls",
                    Cover::Reality { .. } => "reality",
                };
                format!("{name}, {}, {speech} {cover}", server.address())
            }
            Way::Tunnel(tunnel) => {
                let (peer, mask) = (&tunnel.peers[0], tunnel.mask.is_some());
                format!("{name}, {}:{}, tunnel {mask}", peer.host, peer.port)
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_file_of_clash_is_read() {
        let text = format!(
            r#"
port: 7890
proxies:
  - name: "nl-reality"
    type: vless
    server: 198.51.100.7
    port: 443
    uuid: {ID}
    network: tcp
    tls: true
    flow: xtls-rprx-vision
    servername: www.example.com
    client-fingerprint: chrome
    reality-opts: {{ public-key: {PBK}, short-id: 6ba85179e30d4fc2 }}
  - {{ name: ws, type: vmess, server: h.example, port: 80, uuid: {ID}, alterId: 0, cipher: auto,
      network: ws, ws-opts: {{ path: /a, headers: {{ Host: b.example }} }} }}
  - {{ name: hop, type: hysteria2, server: hy.example, ports: 443/20000-30000, password: a,
      obfs: salamander, obfs-password: b, sni: c.example, up: "50 Mbps" }}
  - {{ name: ss, type: ss, server: 1.2.3.4, port: 8388, cipher: aes-256-gcm, password: 12345 }}
  - {{ name: s5, type: socks5, server: "2001:db8::1", port: 1080, username: a, password: b }}
  - name: "awg-1"
    type: wireguard
    server: wg.example.com
    port: 51820
    ip: 10.8.1.2
    private-key: {KEY}
    public-key: {KEY}
    allowed-ips: ['0.0.0.0/0']
    amnezia-wg-option: {{ jc: 4, jmin: 40, jmax: 70, s1: 52, s2: 94, h1: 1234567891,
      h2: 1234567892, h3: 1234567893, h4: 1234567894 }}
  - {{ name: straight, type: direct }}
  - {{ name: t, type: tuic, server: h.example, port: 1 }}
  - {{ name: p, type: ss, server: h.example, port: 1, cipher: aes-256-gcm, password: a, plugin: obfs }}
rules:
  - MATCH,DIRECT
"#
        );
        let lines = lines(&text);
        let told: Vec<_> = lines.iter().map(told).collect();
        assert_eq!(
            told,
            [
                "nl-reality, 198.51.100.7:443, vless true reality",
                "ws, h.example:80, vmess open",
                r#"hop, hy.example:443, hysteria2 Some("443,20000-30000") tls"#,
                "ss, 1.2.3.4:8388, Shadowsocks { cipher: Aes256Gcm }",
                "s5, [2001:db8::1]:1080, Socks5",
                "awg-1, wg.example.com:51820, tunnel true",
                r#"Scheme { scheme: "tuic" }"#,
                "Plugin",
            ]
        );
        assert!(matches!(
            &lines[1],
            Line::Other(Listed { way: Way::Xray(server), .. })
                if matches!(&server.carrier, Carrier::Ws(web) if web.host == "b.example")
        ));
    }

    /// YAML has numbers of many kinds, and none of these is one.
    #[test]
    fn what_looks_like_a_number_stays_as_it_is_written() {
        let text = format!(
            r"
proxies:
  - {{ name: 1.10, type: vless, server: h.example, port: 443, uuid: {ID}, tls: True,
      servername: a.example, reality-opts: {{ public-key: {PBK}, short-id: 6e10 }} }}
  - {{ name: 0x1F, type: ss, server: 1.2.3.4, port: 8388, cipher: aes-256-gcm, password: 1.10 }}
  - {{ name: b, type: http, server: h.example, port: 1, username: 1e5, password: True }}
  - {{ name: c, type: trojan, server: h.example, port: 1, password: a, skip-cert-verify: True }}
"
        );
        let lines = lines(&text);
        let told: Vec<_> = lines.iter().map(told).collect();
        assert_eq!(
            told,
            [
                "1.10, h.example:443, vless false reality",
                "0x1F, 1.2.3.4:8388, Shadowsocks { cipher: Aes256Gcm }",
                "b, h.example:1, Http",
                "Server { reason: Insecure }",
            ]
        );
        let [
            Line::Other(first),
            Line::Other(second),
            Line::Other(third),
            _,
        ] = &lines[..]
        else {
            panic!("{lines:?}");
        };
        assert!(matches!(
            &first.way,
            Way::Xray(server)
                if matches!(&server.cover, Cover::Reality { short_id, .. } if short_id == "6e10")
        ));
        assert_eq!(second.password.expose(), "1.10");
        assert_eq!(third.password.expose(), "True");
        assert!(matches!(&third.way, Way::Proxy(proxy) if proxy.login == "1e5"));
    }

    #[test]
    fn a_file_of_sing_box_is_read() {
        let text = json!({
            "outbounds": [
                { "type": "selector", "tag": "all" },
                { "type": "shadowsocks", "tag": "ss", "server": "198.51.100.5", "server_port": 8388,
                  "method": "2022-blake3-aes-128-gcm", "password": "AAECAwQFBgcICQoLDA0ODw==" },
                { "type": "hysteria2", "tag": "hy2", "server": "hy.example.com",
                  "server_ports": ["20000:30000"], "password": "a",
                  "obfs": { "type": "salamander", "password": "b" },
                  "tls": { "enabled": true, "server_name": "hy.example.com" } },
                { "type": "vless", "tag": "v", "server": "h.example", "server_port": 443, "uuid": ID,
                  "tls": { "enabled": true, "reality": { "enabled": true, "public_key": PBK } },
                  "transport": { "type": "grpc", "service_name": "s" } },
                { "type": "trojan", "tag": "t", "server": "h.example", "server_port": 443,
                  "password": "a", "tls": { "enabled": true, "insecure": true } },
                { "type": "direct", "tag": "direct" }
            ],
            "endpoints": [{ "type": "wireguard", "tag": "wg", "address": ["10.66.0.2/32"],
                "private_key": KEY, "peers": [{ "address": "wg.example.com", "port": 51820,
                "public_key": KEY, "allowed_ips": ["0.0.0.0/0"] }] }]
        });
        let told: Vec<_> = lines(&text.to_string()).iter().map(told).collect();
        assert_eq!(
            told,
            [
                "ss, 198.51.100.5:8388, Shadowsocks { cipher: Blake3Aes128Gcm }",
                r#"hy2, hy.example.com:20000, hysteria2 Some("20000-30000") tls"#,
                "v, h.example:443, vless false reality",
                "Server { reason: Insecure }",
                "wg, wg.example.com:51820, tunnel false",
            ]
        );
    }

    fn xray_file() -> Value {
        json!({ "remarks": "Riga", "outbounds": [
            { "tag": "proxy", "protocol": "vless", "settings": { "vnext": [{
                "address": "198.51.100.7", "port": 443,
                "users": [{ "id": ID, "flow": "xtls-rprx-vision", "encryption": "none" }]
              }] },
              "streamSettings": { "network": "tcp", "security": "reality", "realitySettings": {
                "serverName": "www.example.com", "publicKey": PBK, "shortId": "6ba8" } } },
            { "tag": "direct", "protocol": "freedom" }
        ] })
    }

    #[test]
    fn a_file_of_xray_is_read() {
        let one = "Riga, 198.51.100.7:443, vless true reality";
        assert_eq!(told(&lines(&xray_file().to_string())[0]), one);
        let many = json!([xray_file(), xray_file()]).to_string();
        assert_eq!(
            lines(&many).iter().map(told).collect::<Vec<_>>(),
            [one, one]
        );
    }

    #[test]
    fn a_disguise_nobody_here_can_wear_is_told_about() {
        for settings in ["rawSettings", "tcpSettings"] {
            let mut file = xray_file();
            let stream = &mut file["outbounds"][0]["streamSettings"];
            stream[settings] = json!({ "header": { "type": "none" } });
            assert!(told(&lines(&file.to_string())[0]).ends_with("reality"));
            let stream = &mut file["outbounds"][0]["streamSettings"];
            stream[settings] = json!({ "header": { "type": "http", "request": {} } });
            let wanted = r#"Carrier { name: "http" }"#;
            assert_eq!(told(&lines(&file.to_string())[0]), wanted);
        }
    }

    /// The only server of a file, whole.
    fn only(text: &str) -> Listed {
        match lines(text).pop() {
            Some(Line::Other(listed)) => listed,
            other => panic!("{text}: {other:?}"),
        }
    }

    fn linked(link: &str) -> Listed {
        match crate::route::parse_line(link, &Protocol::Unknown) {
            Line::Other(listed) => listed,
            other => panic!("{link}: {other:?}"),
        }
    }

    #[test]
    fn a_server_behind_another_one_is_not_reached_past_it() {
        let clash = |front: &str| {
            let socks = "type: socks5, server: h.example, port: 1";
            let text = format!(
                "proxies:\n  - {{ name: exit, {socks}, dialer-proxy: {front} }}\n  \
                 - {{ name: front, {socks} }}\n  - {{ name: out, type: direct }}\n  \
                 - {{ name: through, type: direct, dialer-proxy: front }}\n"
            );
            told(&lines(&text)[0])
        };
        let sing_box = |front: &str| {
            let text = json!({ "outbounds": [
                { "type": "socks", "tag": "exit", "server": "h.example", "server_port": 1,
                  "detour": front },
                { "type": "socks", "tag": "front", "server": "h.example", "server_port": 1 },
                { "type": "direct", "tag": "out" },
                { "type": "direct", "tag": "through", "detour": "front" },
                { "type": "direct", "tag": "elsewhere", "override_address": "127.0.0.1" } ] });
            told(&lines(&text.to_string())[0])
        };
        let xray = |front: &str| {
            let mut file = xray_file();
            let other = json!({ "tag": "front", "protocol": "socks" });
            let out = json!({ "tag": "out", "protocol": "freedom",
                "streamSettings": { "finalmask": { "tcp": [{ "type": "fragment" }] } } });
            let through = json!({ "tag": "through", "protocol": "freedom",
                "proxySettings": { "tag": "front" } });
            let elsewhere = json!({ "tag": "elsewhere", "protocol": "freedom",
                "settings": { "redirect": "127.0.0.1:4000" } });
            file["outbounds"][0]["streamSettings"]["sockopt"] = json!({ "dialerProxy": front });
            file["outbounds"]
                .as_array_mut()
                .unwrap()
                .extend([other, out, through, elsewhere]);
            told(&lines(&file.to_string())[0])
        };
        for front in ["front", "through", "elsewhere", "a group"] {
            let wanted = format!("Behind {{ name: {front:?} }}");
            for told in [clash(front), sing_box(front), xray(front)] {
                assert_eq!(told, wanted);
            }
        }
        // Those that only cut what is sent lead straight on.
        for told in [clash("out"), sing_box("out"), xray("out")] {
            assert!(!told.contains("Behind"), "{told}");
        }
        assert_eq!(clash("DIRECT"), "exit, h.example:1, Socks5");
    }

    #[test]
    fn nothing_around_a_proxy_of_xray_is_passed_over() {
        let read = |protocol: &str, stream: Value| {
            let server = json!({ "address": "h.example", "port": 443, "method": "aes-256-gcm",
                "password": "a", "users": [{ "user": "a", "pass": "b" }] });
            let file = json!({ "outbounds": [{ "protocol": protocol,
                "settings": { "servers": [server] }, "streamSettings": stream }] });
            told(&lines(&file.to_string())[0])
        };
        // Panels write this around every server.
        let nothing = json!({ "network": "tcp", "security": "none" });
        assert_eq!(read("http", nothing.clone()), "-, h.example:443, Http");
        assert_eq!(read("socks", nothing.clone()), "-, h.example:443, Socks5");
        assert!(read("shadowsocks", nothing).contains("Aes256Gcm"));
        let tls = json!({ "security": "tls", "tlsSettings": { "serverName": "a.example" } });
        assert_eq!(
            read("http", tls.clone()),
            r#"-, h.example:443, Https { server_name: Some(Name("a.example")), insecure: false }"#
        );
        let carrier = |name: &str| format!("Carrier {{ name: {name:?} }}");
        assert_eq!(read("socks", tls.clone()), carrier("tls"));
        assert_eq!(read("shadowsocks", tls), carrier("tls"));
        let mask = json!({ "finalmask": { "tcp": [{ "type": "sudoku" }] } });
        for protocol in ["http", "socks", "shadowsocks"] {
            assert_eq!(read(protocol, json!({ "network": "ws" })), carrier("ws"));
            assert_eq!(read(protocol, mask.clone()), carrier("sudoku"));
        }
    }

    /// Without it anybody could stand in for the proxy and hear its password.
    #[test]
    fn an_https_proxy_known_by_its_certificate_is_not_taken_without_it() {
        let pin = "ab".repeat(32);
        let clash = |more: &str| {
            format!(
                "proxies:\n  - {{ type: http, server: h.example, port: 443, tls: true, \
                 skip-cert-verify: true{more} }}\n"
            )
        };
        let sing_box = |more: Value| {
            let tls = json!({ "enabled": true, "insecure": true, "certificate_sha256": more });
            let entry = json!({ "type": "http", "server": "h.example", "server_port": 443,
                "tls": tls });
            json!({ "outbounds": [entry] }).to_string()
        };
        let xray = |more: Value| {
            let stream = json!({ "security": "tls", "tlsSettings":
                { "allowInsecure": true, "pinnedPeerCertSha256": more } });
            let entry = json!({ "protocol": "http", "streamSettings": stream,
                "settings": { "address": "h.example", "port": 443 } });
            json!({ "outbounds": [entry] }).to_string()
        };
        for file in [clash(""), sing_box(Value::Null), xray(Value::Null)] {
            let open = "-, h.example:443, Https { server_name: None, insecure: true }";
            assert_eq!(told(&lines(&file)[0]), open, "{file}");
        }
        for file in [
            clash(&format!(", fingerprint: {pin}")),
            clash(", name-cert-verify: a.example"),
            sing_box(json!([STANDARD.encode([0xab; 32])])),
            xray(pin.into()),
        ] {
            let wanted = r#"Scheme { scheme: "HTTPS fingerprint" }"#;
            assert_eq!(told(&lines(&file)[0]), wanted, "{file}");
        }
    }

    #[test]
    fn a_cover_only_clash_knows_is_told_about() {
        let read = |more: &str| {
            let trojan = "type: trojan, server: h.example, port: 443, password: a";
            told(&lines(&format!("proxies:\n  - {{ {trojan}, {more} }}\n"))[0])
        };
        for cover in ["shadow-tls-opts", "restls-opts", "jls-opts", "ss-opts"] {
            let wanted = format!("Carrier {{ name: {cover:?} }}");
            assert_eq!(read(&format!("{cover}: {{ enabled: true }}")), wanted);
        }
        let good = "-, h.example:443, trojan tls";
        assert_eq!(read("ss-opts: { enabled: false }"), good);
    }

    #[test]
    fn a_fingerprint_is_the_same_in_every_file() {
        let pin = "ab".repeat(32);
        let wanted = linked(&format!("trojan://a@h.example:443?pcs={pin},{pin}"));
        let digest = STANDARD.encode([0xab; 32]);
        let sing_box = json!({ "outbounds": [{ "type": "trojan", "server": "h.example",
            "server_port": 443, "password": "a", "tls": { "enabled": true, "insecure": true,
            "certificate_sha256": [digest, digest] } }] });
        assert_eq!(only(&sing_box.to_string()), wanted);
        let clash = format!(
            "proxies:\n  - {{ type: trojan, server: h.example, port: 443, password: a, \
             fingerprint: '{pin},{pin}', skip-cert-verify: true }}\n"
        );
        assert_eq!(only(&clash), wanted);
    }

    #[test]
    fn one_server_is_the_same_in_every_file() {
        let wanted = linked(&format!(
            "vless://{ID}@h.example:443?security=tls&type=xhttp&path=%2Fa&host=b.example\
             &mode=packet-up&sni=a.example&vcn=c.example&fp=firefox&ech=AEX%2BDQ\
             &extra=%7B%22headers%22%3A%7B%22X-A%22%3A%22true%22%7D%2C\
             %22noGRPCHeader%22%3Atrue%2C%22xPaddingBytes%22%3A%22100-200%22%2C\
             %22sessionIDPlacement%22%3A%22cookie%22%2C\
             %22xmux%22%3A%7B%22maxConcurrency%22%3A%2216-32%22%2C%22hKeepAlivePeriod%22%3A30\
             %7D%7D#A"
        ));
        let clash = format!(
            "proxies:\n  - {{ name: A, type: vless, server: h.example, port: 443, uuid: {ID}, \
             tls: true, network: xhttp, servername: a.example, name-cert-verify: c.example, \
             client-fingerprint: firefox, ech-opts: {{ enable: true, config: AEX+DQ }}, \
             xhttp-opts: {{ path: /a, host: b.example, mode: packet-up, headers: {{ X-A: true }}, \
             no-grpc-header: true, x-padding-bytes: 100-200, session-placement: cookie, \
             reuse-settings: {{ max-concurrency: 16-32, h-keep-alive-period: 30 }} }} }}\n"
        );
        assert_eq!(only(&clash), wanted);
        let extra = json!({ "headers": { "X-A": "true" }, "noGRPCHeader": true,
            "xPaddingBytes": "100-200", "sessionIDPlacement": "cookie",
            "xmux": { "maxConcurrency": "16-32", "hKeepAlivePeriod": 30 } });
        let web = json!({ "path": "/a", "host": "b.example", "mode": "packet-up" });
        let with = |more: &Value| {
            let mut all = web.clone();
            let more = more.as_object().unwrap().clone();
            all.as_object_mut().unwrap().extend(more);
            all
        };
        let xray = |settings: &str, xhttp: Value| {
            json!({ "outbounds": [{ "tag": "A", "protocol": "vless",
                "settings": { "address": "h.example", "port": 443, "id": ID, "encryption": "none" },
                "streamSettings": { "network": "splithttp", settings: xhttp, "security": "tls",
                    "tlsSettings": { "serverName": "a.example", "fingerprint": "firefox",
                        "verifyPeerCertByName": "c.example", "echConfigList": "AEX+DQ" } } }] })
        };
        // Beside `extra` Xray looks at none of the others.
        let beside = with(&json!({ "extra": extra, "noSSEHeader": true }));
        for (settings, xhttp) in [
            ("xhttpSettings", with(&extra)),
            ("splithttpSettings", with(&extra)),
            ("xhttpSettings", beside),
        ] {
            let file = xray(settings, xhttp).to_string();
            assert_eq!(only(&file), wanted, "{file}");
        }
        let elsewhere = clash.replace("mode: packet-up", "download-settings: { path: /b }");
        assert_eq!(
            told(&lines(&elsewhere)[0]),
            r#"Carrier { name: "download-settings" }"#
        );
    }

    #[test]
    fn the_key_of_ech_and_the_check_of_reality_come_along() {
        let ech = |text: &str| match only(text).way {
            Way::Xray(server) => match server.cover {
                Cover::Tls { ech, .. } => ech,
                Cover::Reality { mldsa, .. } => mldsa,
                Cover::None => String::new(),
            },
            other => panic!("{other:?}"),
        };
        let sing_box = |told: Value| {
            let tls = json!({ "enabled": true, "server_name": "a.example", "ech": told });
            ech(
                &json!({ "outbounds": [{ "type": "trojan", "server": "h.example",
                "server_port": 443, "password": "a", "tls": tls }] })
                .to_string(),
            )
        };
        let pem = [
            "-----BEGIN ECH CONFIGS-----",
            "AEX+",
            "DQ==",
            "-----END ECH CONFIGS-----",
        ];
        assert_eq!(
            sing_box(json!({ "enabled": true, "config": pem })),
            "AEX+DQ=="
        );
        let folded = pem.join("\n");
        assert_eq!(
            sing_box(json!({ "enabled": true, "config": folded })),
            "AEX+DQ=="
        );
        assert_eq!(sing_box(json!({ "enabled": false, "config": pem })), "");
        // Whoever has no key asks for it, for the site of the certificate or for another one.
        let clash = |more: &str| {
            ech(&format!(
                "proxies:\n  - {{ type: trojan, server: h.example, port: 443, password: a, \
                 ech-opts: {{ enable: true{more} }} }}\n"
            ))
        };
        let named = json!({ "enabled": true, "query_server_name": "b.example" });
        for (told, wanted) in [
            (sing_box(json!({ "enabled": true })), ECH_FROM),
            (clash(""), ECH_FROM),
            (sing_box(named), "b.example+https://1.1.1.1/dns-query"),
            (
                clash(", query-server-name: b.example"),
                "b.example+https://1.1.1.1/dns-query",
            ),
        ] {
            assert_eq!(told, wanted);
        }
        let mut file = xray_file();
        let reality = &mut file["outbounds"][0]["streamSettings"]["realitySettings"];
        reality["mldsa65Verify"] = "abc".into();
        assert_eq!(ech(&file.to_string()), "abc");
    }

    #[test]
    fn a_tunnel_of_a_newer_amneziawg_is_refused_in_a_file_of_clash_as_well() {
        let read = |mask: &str| {
            let text = format!(
                "proxies:\n  - {{ type: wireguard, server: h.example, port: 1, ip: 10.0.0.2, \
                 private-key: {KEY}, public-key: {KEY}, amnezia-wg-option: {{ jc: 4, jmin: 40, \
                 jmax: 70, {mask} }} }}\n"
            );
            told(&lines(&text)[0])
        };
        assert!(read("header-protection-key: abc").contains("TooNew"));
        let good = "-, h.example:1, tunnel true";
        assert_eq!(read("disable-cookies: false, version: 2"), good);
        assert_eq!(read(r#""s1 = 1\nPrivateKey": x"#), good);
    }

    #[test]
    fn the_vpns_of_a_file_of_xray_are_read() {
        let wireguard = json!({ "outbounds": [{ "protocol": "wireguard", "tag": "wg", "settings": {
            "secretKey": KEY, "address": ["10.0.0.2/32"], "mtu": 1400, "remoteDNS": ["10.0.0.1"],
            "peers": [{ "endpoint": "h.example:51820", "publicKey": KEY, "keepAlive": 25 }] } }] });
        let file = format!(
            "[Interface]\nPrivateKey = {KEY}\nAddress = 10.0.0.2/32\nMTU = 1400\n\
             DNS = 10.0.0.1\n[Peer]\nPublicKey = {KEY}\nEndpoint = h.example:51820\n\
             AllowedIPs = 0.0.0.0/0, ::/0\nPersistentKeepalive = 25\n"
        );
        let conf = parse_conf(&file).unwrap();
        let read = only(&wireguard.to_string());
        assert_eq!(read.name.as_deref(), Some("wg"));
        assert_eq!(
            (read.way, read.password),
            (Way::Tunnel(conf.tunnel), conf.keys)
        );

        let hysteria = json!({ "outbounds": [{ "protocol": "hysteria", "tag": "A",
            "settings": { "version": 2, "address": "h.example", "port": 443 },
            "streamSettings": { "network": "hysteria", "security": "tls",
                "tlsSettings": { "serverName": "a.example" },
                "hysteriaSettings": { "version": 2, "auth": "s3cret" },
                "finalmask": {
                    "udp": [{ "type": "salamander", "settings": { "password": "m4sk" } },
                        { "type": "udphop", "settings": { "mode": "intervalRemote",
                          "remotePorts": "20000-30000" } }],
                    "quicParams": { "congestion": "brutal", "brutalUp": "50 mbps" } } } }] });
        let link = "hy2://s3cret@h.example:20000-30000?sni=a.example&obfs=salamander\
                    &obfs-password=m4sk&up=50#A";
        assert_eq!(only(&hysteria.to_string()), linked(link));
    }

    #[test]
    fn a_speed_of_zero_is_no_speed() {
        let text = "proxies:\n  - { type: hysteria2, server: h.example, port: 443, password: a, \
                    up: 0, down: 0 }\n";
        assert_eq!(only(text), linked("hy2://a@h.example:443"));
    }

    /// As Qt does it: the length and then `zlib`.
    fn key_of_amnezia(json: &Value) -> String {
        let text = json.to_string();
        let mut packed = u32::try_from(text.len()).unwrap().to_be_bytes().to_vec();
        let mut encoder = ZlibEncoder::new(&mut packed, Compression::default());
        encoder.write_all(text.as_bytes()).unwrap();
        encoder.finish().unwrap();
        format!("vpn://{}", URL_SAFE_NO_PAD.encode(packed))
    }

    #[test]
    fn a_key_of_amnezia_is_read() {
        let file = format!(
            "[Interface]\nAddress = 10.8.1.2/32\nDNS = $PRIMARY_DNS, $SECONDARY_DNS\n\
             PrivateKey = {KEY}\nJc = 4\nJmin = 40\nJmax = 70\nS1 = 52\nS2 = 94\nH1 = 11\n\
             H2 = 12\nH3 = 13\nH4 = 14\n[Peer]\nPublicKey = {KEY}\n\
             AllowedIPs = 0.0.0.0/0, ::/0\nEndpoint = 198.51.100.9:41234\n"
        );
        let key = |container: Value| {
            key_of_amnezia(
                &json!({ "description": "Home", "dns1": "1.1.1.1", "dns2": "1.0.0.1",
                "defaultContainer": "amnezia-awg", "containers": [container] }),
            )
        };
        let read = |key: String| told(&crate::route::parse_line(&key, &Protocol::Unknown));
        let awg = json!({ "container": "amnezia-awg",
            "awg": { "last_config": json!({ "config": file }).to_string() } });
        assert_eq!(read(key(awg)), "Home, 198.51.100.9:41234, tunnel true");
        let xray = json!({ "container": "amnezia-xray",
            "xray": { "last_config": xray_file().to_string() } });
        assert_eq!(
            read(key(xray)),
            "Home, 198.51.100.7:443, vless true reality"
        );
        let other = json!({ "container": "amnezia-openvpn", "openvpn": { "last_config": "{}" } });
        assert_eq!(read(key(other)), r#"Scheme { scheme: "amnezia-openvpn" }"#);
        assert_eq!(read("vpn://rubbish".to_owned()), "Form");
        let endless = json!({ "container": "a".repeat(1 << 20) });
        assert_eq!(read(key(endless)), "Form");
    }

    #[test]
    fn a_list_may_hide_in_base64() {
        let list =
            format!("vless://{ID}@h.example:443?security=tls#a\ntrojan://b@h.example:443#b\n");
        let hidden = base64::engine::general_purpose::STANDARD.encode(list);
        let folded = hidden
            .as_bytes()
            .chunks(40)
            .map(|line| std::str::from_utf8(line).unwrap());
        let told: Vec<_> = lines(&folded.collect::<Vec<_>>().join("\r\n"))
            .iter()
            .map(told)
            .collect();
        assert_eq!(
            told,
            [
                "a, h.example:443, vless false tls",
                "b, h.example:443, trojan tls"
            ]
        );
    }

    #[test]
    fn what_is_no_file_is_a_list_or_nothing() {
        for text in [
            "1.2.3.4:80\n5.6.7.8:90",
            "vless://a@h.example:443",
            "<html><body>403</body></html>",
            "{\"error\": \"not found\"}",
            "{ broken",
            "",
        ] {
            assert_eq!(parse_config(text, &Protocol::Unknown, 9), None, "{text}");
        }
        for text in ["proxies: []", "proxies:"] {
            let nothing = parse_config(text, &Protocol::Unknown, 9);
            assert_eq!(nothing, Some(Vec::new()), "{text}");
        }
    }

    #[test]
    fn a_text_with_more_servers_than_wanted_is_refused() {
        let file = xray_file();
        let list = "1.2.3.4:80\n5.6.7.8:90\n";
        for text in [
            list.to_owned(),
            json!([file, file]).to_string(),
            "proxies: [{ name: a }, { name: b }]".to_owned(),
            base64::engine::general_purpose::STANDARD.encode("http://1.2.3.4:80\n".repeat(2)),
        ] {
            let read = |most| parse_any(&text, &Protocol::Unknown, most);
            assert_eq!(read(1), None, "{text}");
            assert_eq!(read(2).map(|lines| lines.len()), Some(2), "{text}");
        }
    }

    /// Nine lines that would unfold into a billion values.
    #[test]
    fn a_file_that_unfolds_for_ever_is_refused() {
        let mut text = "a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n".to_owned();
        for number in 1..10 {
            let last = format!("*a{}", number - 1);
            let line = format!("a{number}: &a{number} [{}]\n", vec![last; 10].join(", "));
            text += &line;
        }
        text += "proxies:\n  - { name: a, type: *a9 }\n";
        let since = std::time::Instant::now();
        assert_eq!(parse_config(&text, &Protocol::Unknown, 9), None);
        assert!(since.elapsed().as_secs() < 5, "{:?}", since.elapsed());
    }

    #[test]
    fn a_long_text_is_not_repeated_without_an_end() {
        // Written as a text, as a number and as a name of a setting.
        for (long, entry) in [("a", "{ a: *a }"), ("1", "{ a: *a }"), ("a", "{ *a : a }")] {
            let long = long.repeat(1 << 20);
            let text = |entries| {
                format!(
                    "a: &a {long}\nproxies: [{}]",
                    [entry].repeat(entries).join(", ")
                )
            };
            assert!(parse_config(&text(10), &Protocol::Unknown, 9).is_some());
            assert_eq!(parse_config(&text(100), &Protocol::Unknown, 9), None);
        }
    }

    #[test]
    fn a_block_of_settings_may_be_repeated_in_every_proxy() {
        let block = "type: http, server: h.example, port: 1, username: u, password: 1.10";
        let proxy = "{ <<: *p, name: a, port: 2 }";
        let proxies = vec![proxy; 40_000].join(", ");
        let text = format!("p: &p {{ {block} }}\nproxies: [{proxies}]");
        let read = parse_config(&text, &Protocol::Unknown, 50_000).unwrap();
        assert_eq!(read.len(), 40_000);
        let Line::Other(first) = &read[0].1 else {
            panic!("{:?}", read[0]);
        };
        assert_eq!(first.password.expose(), "1.10");
        assert_eq!(told(&read[0].1), "a, h.example:2, Http");
        let several = "a: &a { type: http, port: 1 }\nb: &b { server: h.example, port: 2 }\n\
                       proxies: [{ <<: [*a, *b], name: c }]";
        assert_eq!(told(&lines(several)[0]), "c, h.example:1, Http");
    }

    #[test]
    fn the_name_of_a_file_is_cut_before_its_servers_take_it() {
        let mut file = xray_file();
        file["remarks"] = "a".repeat(1000).into();
        let name = "a".repeat(RouteName::MAX_CHARS);
        let wanted = format!("{name}, 198.51.100.7:443, vless true reality");
        assert_eq!(told(&lines(&file.to_string())[0]), wanted);
    }

    #[test]
    fn a_value_cannot_begin_a_line_of_its_own() {
        let text = json!({ "endpoints": [{ "type": "wireguard", "private_key": KEY,
            "address": ["10.0.0.2/32"], "dns": "1.1.1.1\nPrivateKey = x", "peers": [{
            "address": "h.example", "port": 1, "public_key": KEY }] }] });
        assert_eq!(
            told(&lines(&text.to_string())[0]),
            "-, h.example:1, tunnel false"
        );
    }
}
