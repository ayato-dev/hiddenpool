//! The settings of Xray for one server (03 §5.9, §5.10). The names are those of the version in
//! the list of programs; `xray run -test` says whether it takes them.

use hp_domain::Secret;
use hp_domain::route::xray::{Carrier, Cover, Server, ServerKeys, Speech, Web};
use serde_json::{Map, Value, json};

use super::{Door, Ready, Start};

/// How often Hysteria2 goes over to another port, in seconds.
const HOP_EVERY: &str = "30";

pub fn start(server: &Server, keys: &ServerKeys, door: &Door) -> Start {
    let settings = settings(server, keys, door).to_string();
    Start {
        args: ["run", "-config", "stdin:"].map(Into::into).into(),
        input: Secret::new(settings.into_bytes()),
        ready: Ready::LetsIn,
    }
}

/// One way in and one way out: there is nowhere else for a connection to go.
fn settings(server: &Server, keys: &ServerKeys, door: &Door) -> Value {
    json!({
        "log": { "loglevel": "warning", "access": "none", "dnsLog": false },
        "inbounds": [{
            "listen": "127.0.0.1",
            "port": door.port,
            "protocol": "socks",
            "settings": {
                "auth": "password",
                "accounts": [{ "user": door.login, "pass": door.password }],
                "udp": true,
                "ip": "127.0.0.1",
            },
            "sniffing": { "enabled": false },
        }],
        "outbounds": [way_out(server, keys)],
    })
}

fn way_out(server: &Server, keys: &ServerKeys) -> Value {
    let (host, port, secret) = (server.host.to_string(), server.port, keys.main.expose());
    let to_user =
        |user: Value| json!({ "vnext": [{ "address": host, "port": port, "users": [user] }] });
    let (protocol, settings) = match &server.speech {
        Speech::Vless { vision, encryption } => {
            let encryption = encryption.as_deref().unwrap_or("none");
            let mut user = json!({ "id": secret, "encryption": encryption });
            if *vision {
                user["flow"] = json!("xtls-rprx-vision");
            }
            ("vless", to_user(user))
        }
        Speech::Vmess { cipher } => {
            let user = json!({ "id": secret, "security": cipher.name() });
            ("vmess", to_user(user))
        }
        Speech::Trojan => {
            let servers = json!([{ "address": host, "port": port, "password": secret }]);
            ("trojan", json!({ "servers": servers }))
        }
        Speech::Hysteria2 { .. } => (
            "hysteria",
            json!({ "version": 2, "address": host, "port": port }),
        ),
    };
    let mut stream = carrier(server);
    cover(server, &mut stream);
    if let Speech::Hysteria2 { ports, up, down } = &server.speech {
        let mut masks = Vec::new();
        if !keys.mask.is_empty() {
            let password = keys.mask.expose();
            masks.push(json!({ "type": "salamander", "settings": { "password": password } }));
        }
        if let Some(ports) = ports {
            let hop = json!({
                "mode": "intervalRemote", "remotePorts": ports, "interval": HOP_EVERY,
            });
            masks.push(json!({ "type": "udphop", "settings": hop }));
        }
        let mut finalmask = json!({ "udp": masks });
        if up.is_some() || down.is_some() {
            let mut speed = Map::from_iter([("congestion".to_owned(), json!("brutal"))]);
            for (key, megabits) in [("brutalUp", up), ("brutalDown", down)] {
                if let Some(megabits) = megabits {
                    speed.insert(key.to_owned(), json!(format!("{megabits} mbps")));
                }
            }
            finalmask["quicParams"] = Value::Object(speed);
        }
        stream.insert("network".into(), json!("hysteria"));
        let settings = json!({ "version": 2, "auth": secret });
        stream.insert("hysteriaSettings".into(), settings);
        stream.insert("finalmask".into(), finalmask);
    }
    json!({ "protocol": protocol, "settings": settings, "streamSettings": stream })
}

fn carrier(server: &Server) -> Map<String, Value> {
    let site = |web: &Web| json!({ "path": web.path, "host": web.host });
    let (network, settings) = match &server.carrier {
        Carrier::Raw => ("raw", None),
        Carrier::Ws(web) => ("ws", Some(("wsSettings", site(web)))),
        Carrier::Httpupgrade(web) => ("httpupgrade", Some(("httpupgradeSettings", site(web)))),
        Carrier::Grpc {
            service,
            multi,
            authority,
        } => {
            let settings = json!({
                "serviceName": service, "multiMode": multi, "authority": authority,
            });
            ("grpc", Some(("grpcSettings", settings)))
        }
        Carrier::Xhttp { web, mode, extra } => {
            let mut settings = site(web);
            settings["mode"] = json!(if mode.is_empty() { "auto" } else { mode });
            settings["extra"] = json!(extra);
            ("xhttp", Some(("xhttpSettings", settings)))
        }
    };
    let mut stream = Map::from_iter([("network".to_owned(), json!(network))]);
    stream.extend(settings.map(|(key, settings)| (key.to_owned(), settings)));
    stream
}

fn cover(server: &Server, stream: &mut Map<String, Value>) {
    let host = server.host.to_string();
    let or_host = |name: &String| {
        if name.is_empty() {
            host.clone()
        } else {
            name.clone()
        }
    };
    let (security, settings) = match &server.cover {
        Cover::None => ("none", None),
        Cover::Tls {
            name,
            browser,
            alpn,
            ech,
            pin,
            checked_name,
        } => {
            let mut settings = json!({ "serverName": or_host(name) });
            if matches!(server.speech, Speech::Hysteria2 { .. }) {
                settings["alpn"] = json!(["h3"]);
            } else {
                settings["fingerprint"] = json!(browser.name());
                if !alpn.is_empty() {
                    settings["alpn"] = json!(alpn);
                }
            }
            for (key, told) in [
                ("echConfigList", ech),
                ("pinnedPeerCertSha256", pin),
                ("verifyPeerCertByName", checked_name),
            ] {
                if !told.is_empty() {
                    settings[key] = json!(told);
                }
            }
            ("tls", Some(("tlsSettings", settings)))
        }
        Cover::Reality {
            name,
            browser,
            public_key,
            short_id,
            spider,
            mldsa,
        } => {
            let mut settings = json!({
                "serverName": or_host(name),
                "fingerprint": browser.name(),
                "publicKey": public_key,
                "shortId": short_id,
                "spiderX": spider,
            });
            if !mldsa.is_empty() {
                settings["mldsa65Verify"] = json!(mldsa);
            }
            ("reality", Some(("realitySettings", settings)))
        }
    };
    stream.insert("security".into(), json!(security));
    stream.extend(settings.map(|(key, settings)| (key.to_owned(), settings)));
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a broken helper must fail its test")]
mod tests {
    use std::process::{Command, Stdio};

    use hp_domain::route::{Line, Listed, Protocol, Way, parse_line};

    use super::*;

    const ID: &str = "0c5a4c8e-2f6b-4d3a-9e1f-7a8b9c0d1e2f";
    const PBK: &str = "jNXHt1yRo0vDuchQlIP6Z0ZvjT3KtzVI-T4E7RoLJS0";

    fn door() -> Door {
        Door {
            port: 41873.try_into().unwrap(),
            login: "in".into(),
            password: "out".into(),
        }
    }

    fn settings_of(link: &str) -> Value {
        match parse_line(link, &Protocol::Unknown) {
            Line::Other(Listed {
                way: Way::Xray(server),
                password,
                ..
            }) => settings(&server, &ServerKeys::read(password.expose()), &door()),
            other => panic!("{link}: {other:?}"),
        }
    }

    #[test]
    fn there_is_one_way_in_and_one_way_out() {
        let settings = settings_of(&format!(
            "vless://{ID}@198.51.100.7:443?flow=xtls-rprx-vision&security=reality\
             &sni=www.example.com&pbk={PBK}&sid=6ba85179e30d4fc2&spx=%2F#a"
        ));
        assert_eq!(settings["inbounds"].as_array().unwrap().len(), 1);
        assert_eq!(settings["inbounds"][0]["listen"], "127.0.0.1");
        assert_eq!(settings["inbounds"][0]["settings"]["auth"], "password");
        assert_eq!(
            settings["outbounds"],
            json!([{
                "protocol": "vless",
                "settings": { "vnext": [{ "address": "198.51.100.7", "port": 443, "users": [{
                    "id": ID, "encryption": "none", "flow": "xtls-rprx-vision"
                }] }] },
                "streamSettings": {
                    "network": "raw", "security": "reality", "realitySettings": {
                        "serverName": "www.example.com", "fingerprint": "chrome",
                        "publicKey": PBK, "shortId": "6ba85179e30d4fc2", "spiderX": "/"
                    }
                }
            }])
        );
        assert!(settings.get("dns").is_none() && settings.get("routing").is_none());
    }

    /// Needs the real program: `HIDDENPOOL_XRAY` is the way to it.
    #[test]
    #[ignore = "needs Xray"]
    #[allow(
        clippy::disallowed_methods,
        reason = "a question to the program itself"
    )]
    fn xray_takes_all_of_these() {
        let xray = std::env::var_os("HIDDENPOOL_XRAY").unwrap();
        let pin = "ab".repeat(32);
        for link in [
            format!("vless://{ID}@h.example:443?type=ws&security=tls&path=%2Fa&host=b.c"),
            format!("vless://{ID}@h.example:443?type=grpc&security=tls&serviceName=a&mode=multi"),
            format!("vless://{ID}@h.example:443?type=httpupgrade&security=tls&alpn=http%2F1.1"),
            format!("vless://{ID}@h.example:443?type=xhttp&security=reality&pbk={PBK}&fp=safari"),
            format!("vless://{ID}@1.2.3.4:443?security=tls&pcs={pin},{pin}&fp=edge"),
            format!("vless://{ID}@1.2.3.4:443?security=tls&sni=a.b&vcn=b.c,d.e&allowInsecure=1"),
            format!("vless://{ID}@192.168.1.2:80?encryption=none&security=none&type=ws&path=/a"),
            format!(
                "vless://{ID}@h.example:443?type=xhttp&security=tls&ech=AEX%2BDQ&extra=\
                 %7B%22noGRPCHeader%22%3Atrue%2C%22xmux%22%3A%7B%22maxConcurrency%22%3A\
                 %2216-32%22%2C%22hKeepAlivePeriod%22%3A30%7D%7D"
            ),
            "trojan://a@h.example:443?ech=https%3A%2F%2F1.1.1.1%2Fdns-query".into(),
            format!("vmess://{ID}@h.example:443?encryption=zero"),
            "trojan://a@[2001:db8::1]:443?fp=ios".into(),
            format!(
                "hy2://a@h.example:443,20000-30000?obfs=salamander&obfs-password=m&up=50\
                 &down=100&pinSHA256={pin}"
            ),
            "hy2://a@h.example".into(),
            "hy2://a@h.example:443?mport=20000-30000".into(),
        ] {
            let mut test = Command::new(&xray)
                .args(["run", "-test", "-config", "stdin:"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let settings = settings_of(&link).to_string();
            std::io::Write::write_all(&mut test.stdin.take().unwrap(), settings.as_bytes())
                .unwrap();
            let said = test.wait_with_output().unwrap();
            let words = String::from_utf8_lossy(&said.stdout).into_owned();
            assert!(said.status.success(), "{link}: {words}");
        }
    }
}
