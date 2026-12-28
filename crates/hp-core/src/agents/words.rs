//! What agents are told when something does not work, and what is kept of their calls: neither
//! passwords, nor what they type, nor where exactly on a site they are.

use hp_domain::command::{Command, CommandName};
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::id::ProfileId;
use hp_domain::page::site;
use hp_mcp::Refusal;
use serde_json::{Value, json};

/// The longest parameters the journal keeps, in bytes.
const LONGEST: usize = 4096;

pub fn refusal(error: &CommandError) -> Refusal {
    let args = &error.message.args;
    let detail = args.get("detail").map(String::as_str);
    let hint = hint(error.code);
    let mut message = match detail {
        Some(detail) if hint.is_empty() => detail.to_owned(),
        Some(detail) => format!("{detail}. {hint}"),
        None => hint.to_owned(),
    };
    let known = ["detail", "command", "field"];
    for (key, value) in args
        .iter()
        .filter(|(key, _)| !known.contains(&key.as_str()))
    {
        message = format!("{message} ({key}: {value})");
    }
    if error.code == ErrorCode::Internal {
        message = format!("{message} Number {} in the log.", error.error_id);
    }
    Refusal {
        code: error.code.as_str().to_owned(),
        message,
    }
}

/// What to do next.
fn hint(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::ValidationError
        | ErrorCode::PageProblem
        | ErrorCode::ProfileNotRunning
        | ErrorCode::ProfileNotManaged
        | ErrorCode::ProfileWithPerson
        | ErrorCode::ProfileWithOtherAgent
        | ErrorCode::TabNotFound
        | ErrorCode::Timeout => "",
        ErrorCode::Busy => "Try again a little later.",
        ErrorCode::Cancelled => "Do not go on: ask the person.",
        ErrorCode::StorageError | ErrorCode::DiskFull => {
            "The data cannot be written: tell the person."
        }
        ErrorCode::NotAllowed => "This is not for you.",
        ErrorCode::ConfirmationRequired => "This needs the word of the person.",
        ErrorCode::AppNotRunning => "HiddenPool is not running.",
        ErrorCode::ProfileNotFound => "There is no such profile: look at profile_list.",
        ErrorCode::ProfileInTrash => "The profile is in the bin: profile_restore brings it back.",
        ErrorCode::ProfileLocked => {
            "The profile has a password. Only the person can unlock it, in the window of HiddenPool."
        }
        ErrorCode::ProfileRunning => "The profile is open: close it with profile_stop first.",
        ErrorCode::GroupNotFound => "There is no such group: look at group_list.",
        ErrorCode::StageNotFound => "There is no such stage: look at stage_list.",
        ErrorCode::EngineNotInstalled => {
            "The browser of this profile is not installed: look at engine_list."
        }
        ErrorCode::EngineInUse => "Profiles need this version of the browser.",
        ErrorCode::RouteNotFound => "There is no such proxy: look at route_list.",
        ErrorCode::RouteInUse => "Profiles go through it: give reassign_to.",
        ErrorCode::ExtensionNotFound => "There is no such extension: look at extension_list.",
        ErrorCode::VaultLocked => "The passwords of proxies cannot be read: tell the person.",
        ErrorCode::AgentNotFound => "HiddenPool does not know you any more.",
        ErrorCode::Internal => "Something has gone wrong inside HiddenPool: tell the person.",
    }
}

/// The parameters of a call as a person may see them.
pub fn shown(command: &Command) -> Value {
    let mut params = command.params();
    // The whole address opens it to anybody.
    if let Command::SubscriptionAdd(request) = command {
        params["url"] = json!(site(request.url.expose()));
    }
    let text = match command {
        Command::PageType(request) => Some(request.text.as_str()),
        Command::DialogRespond(request) => request.text.as_deref(),
        Command::RouteImport(request) => Some(request.text.expose()),
        Command::CookieImport(request) => request.text.as_deref(),
        _ => None,
    };
    if let Some(text) = text {
        params["text"] = json!(format!("… {}", text.chars().count()));
    }
    hide(&mut params);
    params
}

fn hide(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|_, value| !value.is_null());
            for (name, value) in fields {
                match (name.as_str(), &*value) {
                    ("password", Value::String(password)) if !password.is_empty() => {
                        *value = json!("…");
                    }
                    ("url", Value::String(address)) => *value = json!(site(address)),
                    // Those a profile opens with.
                    ("pages", Value::Array(pages)) => {
                        let pages = pages.iter().filter_map(Value::as_str);
                        *value = pages.map(site).collect();
                    }
                    _ => hide(value),
                }
            }
        }
        Value::Array(values) => values.iter_mut().for_each(hide),
        _ => {}
    }
}

/// For the journal.
pub fn short(params: &Value) -> String {
    let mut text = params.to_string();
    if text.len() > LONGEST {
        let end = (0..=LONGEST).rev().find(|end| text.is_char_boundary(*end));
        text.truncate(end.unwrap_or(0));
        text.push('…');
    }
    text
}

/// The profiles a call is about.
pub fn profiles(command: &Command) -> Vec<ProfileId> {
    let params = command.params();
    let many = params["profile_ids"].as_array().into_iter().flatten();
    let all = params.get("profile_id").into_iter().chain(many);
    all.filter_map(|id| id.as_str()?.parse().ok()).collect()
}

/// The profiles a command has made, from its `answer`.
pub fn made(command: CommandName, answer: &Value) -> Vec<ProfileId> {
    let cards = match command {
        CommandName::ProfileCreate => answer["profiles"].as_array().map_or(&[][..], Vec::as_slice),
        CommandName::ProfileClone => std::slice::from_ref(answer),
        _ => &[],
    };
    let ids = cards.iter().map(|card| &card["id"]);
    ids.filter_map(|id| id.as_str()?.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use hp_domain::command::Caller;

    use super::*;

    fn command(name: &str, params: Value) -> Command {
        Command::from_json(name, params, &Caller::Ui).unwrap()
    }

    #[test]
    fn nothing_secret_is_kept() {
        let id = ProfileId::new();
        let typed = json!({ "profile_id": id, "ref": "e1", "text": "Se:cr€t" });
        let kept = short(&shown(&command("page_type", typed)));
        assert!(kept.contains("… 7") && !kept.contains("Se:cr"), "{kept}");
        let address = json!({ "profile_id": id, "url": "https://a.example/reset?token=abc" });
        let kept = shown(&command("page_navigate", address));
        assert_eq!(kept["url"], "https://a.example");
        let address = json!({ "profile_id": id, "url": "ada:hunter2@a.example:8080/x" });
        let kept = shown(&command("page_navigate", address));
        assert_eq!(kept["url"], "https://a.example:8080");
        let pages =
            json!({ "startup": { "pages": ["https://ada:hunter2@a.example/x?token=abc"] } });
        let update = json!({ "profile_id": id, "patch": { "launch": pages } });
        let kept = shown(&command("profile_update", update));
        let kept = &kept["patch"]["launch"]["startup"]["pages"];
        assert_eq!(kept, &json!(["https://a.example"]));
        let proxy = json!({ "kind": "proxy", "protocol": "socks5", "host": "a.example", "port": 1,
            "login": "ada", "password": "hunter2" });
        let kept = short(&shown(&command("route_create", proxy)));
        assert!(kept.contains("ada") && !kept.contains("hunter2"), "{kept}");
        let list = json!({ "text": "1.1.1.1:80:ada:hunter2" });
        assert_eq!(shown(&command("route_import", list))["text"], "… 22");
        let subscription = json!({ "url": "https://a.example/sub/abc" });
        let kept = shown(&command("subscription_add", subscription));
        assert_eq!(kept, json!({ "url": "https://a.example" }));
    }

    #[test]
    fn a_script_is_shown_whole_and_kept_short() {
        let script = "é".repeat(5000);
        let params = json!({ "profile_id": ProfileId::new(), "script": script });
        let shown = shown(&command("page_evaluate", params));
        assert_eq!(shown["script"], script);
        assert!(short(&shown).len() <= LONGEST + '…'.len_utf8());
    }

    #[test]
    fn the_profiles_of_a_call_are_known() {
        let (one, two) = (ProfileId::new(), ProfileId::new());
        let many = command("profile_trash", json!({ "profile_ids": [one, two] }));
        assert_eq!(profiles(&many), [one, two]);
        assert_eq!(
            profiles(&command("tab_list", json!({ "profile_id": one }))),
            [one]
        );
        assert_eq!(profiles(&command("group_list", json!({}))), []);
    }
}
