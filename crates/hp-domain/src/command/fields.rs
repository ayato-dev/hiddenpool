//! A field nobody knows is refused rather than overlooked: a misspelled one says less than was
//! meant, and the command does more.

use serde_json::Value;

/// The first field of `value` that the `schema` does not have, with the way to it: `patch.nmae`.
pub fn unknown(schema: &Value, value: &Value) -> Option<String> {
    let mut parts = Vec::new();
    take_apart(schema, &mut parts);
    match value {
        Value::Object(_) if parts.iter().any(|part| takes_anything(part)) => None,
        Value::Object(fields) => fields.iter().find_map(|(name, value)| {
            let known = parts.iter().filter_map(|part| part["properties"].get(name));
            let known: Vec<&Value> = known.collect();
            if known.is_empty() {
                return Some(name.clone());
            }
            unknown_to_all(&known, value).map(|inside| format!("{name}.{inside}"))
        }),
        Value::Array(values) => {
            let items = parts.iter().filter_map(|part| part.get("items"));
            let items: Vec<&Value> = items.collect();
            values
                .iter()
                .find_map(|value| unknown_to_all(&items, value))
        }
        _ => None,
    }
}

/// Of several kinds of a thing it is enough when one has nothing against the `value`.
fn unknown_to_all(schemas: &[&Value], value: &Value) -> Option<String> {
    let mut told = schemas.iter().map(|schema| unknown(schema, value));
    let first = told.next()??;
    told.all(|told| told.is_some()).then_some(first)
}

/// The schema itself and the kinds it is put together from.
fn take_apart<'a>(schema: &'a Value, parts: &mut Vec<&'a Value>) {
    parts.push(schema);
    for several in ["oneOf", "anyOf", "allOf"] {
        let kinds = schema[several].as_array().into_iter().flatten();
        kinds.for_each(|kind| take_apart(kind, parts));
    }
}

/// Fields with names of any kind, or a value nothing is said about.
fn takes_anything(schema: &Value) -> bool {
    let Some(schema) = schema.as_object() else {
        return true;
    };
    let says = ["type", "const", "enum", "oneOf", "anyOf", "allOf"];
    let has_more = schema.get("additionalProperties");
    has_more.is_some_and(|more| *more != false) || !says.iter().any(|it| schema.contains_key(*it))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::command::CommandName;
    use crate::id::{ProfileId, RouteId};

    fn told(name: CommandName, value: &Value) -> Option<String> {
        unknown(name.schema(), value)
    }

    #[test]
    fn a_misspelled_field_is_found_wherever_it_is() {
        let id = ProfileId::new();
        let clear = json!({ "profile_id": id, "site": ["example.com"] });
        assert_eq!(told(CommandName::CookieClear, &clear).unwrap(), "site");
        let update = json!({ "profile_id": id, "patch": { "nmae": "A" } });
        assert_eq!(
            told(CommandName::ProfileUpdate, &update).unwrap(),
            "patch.nmae"
        );
        let launch = json!({ "startup": { "page": [] } });
        let update = json!({ "profile_id": id, "patch": { "launch": launch } });
        let wrong = "patch.launch.startup.page";
        assert_eq!(told(CommandName::ProfileUpdate, &update).unwrap(), wrong);
        // One without parameters of its own.
        assert_eq!(
            told(CommandName::GroupList, &json!({ "a": 1 })).unwrap(),
            "a"
        );
    }

    /// What is put together from several types has the fields of all of them.
    #[test]
    fn every_kind_of_a_proxy_has_its_own_fields() {
        let hops = [RouteId::new(), RouteId::new()];
        let peer = json!({ "public_key": "a", "host": "a.example", "port": 1, "allowed": [] });
        let ways = [
            json!({ "kind": "chain", "hops": hops }),
            json!({ "kind": "tor", "country": "DE", "bridges": "own" }),
            json!({ "kind": "proxy", "protocol": "https", "server_name": "a.example",
                "host": "a.example", "port": 1, "login": "ada" }),
            json!({ "kind": "proxy", "protocol": "shadowsocks", "cipher": "aes-128-gcm",
                "host": "a.example", "port": 1 }),
            json!({ "kind": "tunnel", "addresses": [], "mtu": 1280, "peers": [peer],
                "mask": { "junk_count": 1 } }),
            json!({ "kind": "xray", "protocol": "vless", "vision": true, "host": "a.example",
                "port": 1, "cover": { "security": "reality", "public_key": "a" },
                "carrier": { "network": "xhttp", "path": "/", "extra": { "xmux": { "a": 1 } } } }),
        ];
        let mut wrong = ways.clone();
        wrong[0]["hop"] = json!([]);
        wrong[1]["contry"] = json!("DE");
        wrong[2]["pasword"] = json!("hunter2");
        wrong[3]["ciper"] = json!("a");
        wrong[4]["peers"][0]["alowed"] = json!([]);
        wrong[5]["cover"]["shortid"] = json!("a");
        let missed = [
            "hop",
            "contry",
            "pasword",
            "ciper",
            "peers.alowed",
            "cover.shortid",
        ];
        for ((mut way, mut wrong), missed) in ways.into_iter().zip(wrong).zip(missed) {
            way["password"] = json!("hunter2");
            wrong["name"] = json!("A");
            assert_eq!(told(CommandName::RouteCreate, &way), None, "{way}");
            assert_eq!(told(CommandName::RouteCreate, &wrong).unwrap(), missed);
        }
    }

    #[test]
    fn settings_are_looked_at_by_whoever_keeps_them() {
        let set = json!({ "db": { "backup.daily": false }, "file": null });
        assert_eq!(told(CommandName::SettingsGeneralSet, &set), None);
        assert_eq!(
            told(CommandName::SettingsGeneralSet, &json!({ "bd": {} })).unwrap(),
            "bd"
        );
    }

    /// A schema that says too little, or hides its fields behind a reference, would let all pass.
    #[test]
    fn every_command_knows_its_fields() {
        for name in CommandName::ALL {
            let missed = told(*name, &json!({ "no_such_field": 1 }));
            assert_eq!(
                missed.as_deref(),
                Some("no_such_field"),
                "{}",
                name.as_str()
            );
            let schema = name.schema().to_string();
            assert!(!schema.contains("\"$ref\""), "{}", name.as_str());
        }
    }
}
