//! The commands of the program as tools of the protocol.

use std::sync::{Arc, OnceLock};

use hp_domain::agent::{Area, Rights, Rule};
use hp_domain::command::CommandName;
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};

use crate::is_about_a_page;

/// What an agent with these rights is shown. Whatever it may not do does not take its attention.
pub fn list(rights: &Rights) -> Vec<Tool> {
    let all = all().iter();
    let theirs = all.filter(|(area, _)| rights.rule(*area) != Rule::Deny);
    theirs.map(|(_, tool)| tool.clone()).collect()
}

fn all() -> &'static [(Area, Tool)] {
    static ALL: OnceLock<Vec<(Area, Tool)>> = OnceLock::new();
    ALL.get_or_init(|| {
        let names = CommandName::ALL.iter();
        let tools = names.filter_map(|name| Some((name.area()?, tool(*name))));
        tools.collect()
    })
}

fn tool(name: CommandName) -> Tool {
    let mut schema = match Value::from(name.schema()) {
        Value::Object(schema) => schema,
        _ => <_>::default(),
    };
    for ours in ["$schema", "title"] {
        schema.remove(ours);
    }
    let words = match schema.remove("description") {
        Some(Value::String(words)) => words.replace('\n', " "),
        _ => String::new(),
    };
    let mut schema = plain(schema);
    // A misspelled field is better refused than overlooked.
    schema.insert("additionalProperties".to_owned(), Value::Bool(false));
    let hints = ToolAnnotations::default()
        .read_only(name.meta().read_only)
        .destructive(name.meta().dangerous || name.is_final())
        .open_world(is_about_a_page(name));
    Tool::new(name.as_str(), words, Arc::new(schema)).with_annotations(hints)
}

/// Models of some makers take only one plain object as parameters. Where there are several
/// kinds of them, this has the fields of all, and tells which belong to which.
fn plain(mut schema: Map<String, Value>) -> Map<String, Value> {
    let Some(Value::Array(kinds)) = schema.remove("oneOf") else {
        return schema;
    };
    let mut fields = match schema.remove("properties") {
        Some(Value::Object(fields)) => fields,
        _ => Map::new(),
    };
    let mut names: Map<String, Value> = Map::new();
    for kind in &kinds {
        let Some(own) = kind["properties"].as_object() else {
            continue;
        };
        // The field that tells the kind has one value in each of them.
        let name = own.values().find_map(|field| field["const"].as_str());
        for (field, about) in own {
            if let Some(value) = about.get("const") {
                let values = names.entry(field.clone()).or_insert_with(|| json!([]));
                values
                    .as_array_mut()
                    .into_iter()
                    .for_each(|all| all.push(value.clone()));
                continue;
            }
            let known = fields.entry(field.clone()).or_insert_with(|| about.clone());
            let words = known["description"].as_str().unwrap_or_default();
            let words = match (words.split_once("] "), name) {
                (Some((kinds, words)), Some(name)) if kinds.starts_with("[for ") => {
                    format!("{kinds}, {name}] {words}")
                }
                (_, Some(name)) => format!("[for {name}] {words}"),
                (_, None) => words.to_owned(),
            };
            known["description"] = Value::String(words);
        }
    }
    let mut needed = match schema.remove("required") {
        Some(Value::Array(needed)) => needed,
        _ => Vec::new(),
    };
    for (field, values) in names {
        needed.push(Value::String(field.clone()));
        fields.insert(field, json!({ "type": "string", "enum": values }));
    }
    schema.insert("type".to_owned(), json!("object"));
    schema.insert("properties".to_owned(), Value::Object(fields));
    schema.insert("required".to_owned(), Value::Array(needed));
    schema
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_sees_what_it_may_do() {
        let names = |rights: &Rights| -> Vec<_> {
            let tools = list(rights).into_iter();
            tools.map(|tool| tool.name.into_owned()).collect()
        };
        let look = Rights::all(Rule::Deny).with(Area::ReadPages, Rule::Ask);
        let (look, work) = (names(&look), names(&Rights::default()));
        assert!(look.contains(&"page_snapshot".to_owned()));
        assert!(!look.contains(&"page_click".to_owned()));
        assert!(work.contains(&"page_click".to_owned()));
        assert!(!work.contains(&"settings_general_set".to_owned()));
        assert_eq!(work, names(&Rights::all(Rule::Allow)));
        assert_eq!(names(&Rights::all(Rule::Deny)), [] as [String; 0]);
    }

    #[test]
    fn whatever_reaches_a_page_reaches_the_world() {
        for tool in list(&Rights::default()) {
            let parts = ["page_", "tab_", "dialog_"];
            let is_about_a_page = parts.iter().any(|part| tool.name.starts_with(part));
            let hints = tool.annotations.unwrap();
            assert_eq!(
                hints.open_world_hint,
                Some(is_about_a_page),
                "{}",
                tool.name
            );
        }
    }

    /// Models of some makers refuse a tool whose parameters are not a plain object.
    #[test]
    fn parameters_are_plain_objects() {
        for tool in list(&Rights::default()) {
            assert_eq!(tool.input_schema["type"], "object", "{}", tool.name);
            for strange in ["oneOf", "anyOf", "allOf", "$ref", "$defs"] {
                assert!(
                    !tool.input_schema.contains_key(strange),
                    "{}: {strange}",
                    tool.name
                );
            }
            assert!(tool.name.len() <= 48);
        }
    }

    #[test]
    fn several_kinds_become_one_object() {
        let tools = list(&Rights::default());
        let create = tools
            .iter()
            .find(|tool| tool.name == "route_create")
            .unwrap();
        let schema = Value::Object((*create.input_schema).clone());
        let kinds = schema["properties"]["kind"]["enum"].as_array().unwrap();
        assert!(
            kinds.contains(&json!("chain")) && kinds.contains(&json!("proxy")),
            "{kinds:?}"
        );
        let hops = schema["properties"]["hops"]["description"]
            .as_str()
            .unwrap();
        assert!(hops.starts_with("[for chain"), "{hops}");
        assert!(
            schema["required"]
                .as_array()
                .unwrap()
                .contains(&json!("kind"))
        );
    }
}
