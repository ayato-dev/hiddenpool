#![recursion_limit = "256"]

use std::collections::BTreeSet;

use hp_domain::ErrorCode;
use hp_domain::command::app::AppQuit;
use hp_domain::command::settings::SettingsGeneralSet;
use hp_domain::command::{
    Caller, Command, CommandKind, CommandName, OperationOutcome, OperationRef, Reply, Request,
};
use hp_domain::event::{CoreEvent, OperationEvent, OperationProgress, ProgressDetail, StepKind};
use hp_domain::{AgentId, OperationId};
use serde_json::json;

#[test]
fn from_json_parses_known_command() {
    let cmd = Command::from_json("settings_general_get", json!({}), &Caller::Cli).unwrap();
    assert_eq!(cmd.name(), CommandName::SettingsGeneralGet);
    assert!(cmd.meta().read_only);
}

#[test]
fn unknown_command_is_validation_error() {
    let err = Command::from_json("nope_nope", json!({}), &Caller::Cli).unwrap_err();
    assert_eq!(err.code, ErrorCode::ValidationError);
}

#[test]
fn app_quit_is_an_operation() {
    assert_eq!(AppQuit::META.kind, CommandKind::Operation);
}

fn agent() -> Caller {
    Caller::Mcp {
        agent_id: AgentId::new(),
        name: "c".into(),
    }
}

#[test]
fn ui_only_commands_are_invisible_to_cli_and_mcp() {
    let sees = |caller: &Caller, name| CommandName::visible_to(caller).contains(&name);
    for caller in [Caller::Cli, agent()] {
        for name in [CommandName::ProfileSeal, CommandName::ProfileCreateSealed] {
            assert!(!sees(&caller, name), "{caller:?}");
        }
        assert!(sees(&caller, CommandName::ProfileList), "{caller:?}");
    }
    assert!(sees(&Caller::Ui, CommandName::ProfileSeal));
}

#[test]
fn ui_only_command_parses_like_an_unknown_one_for_cli_and_mcp() {
    let parse = |name, caller| Command::from_json(name, json!({}), &caller);
    for caller in [Caller::Cli, agent()] {
        let unknown = parse("nope_nope", caller.clone()).unwrap_err();
        let hidden = parse("agent_list", caller).unwrap_err();
        assert_eq!(hidden.code, unknown.code);
        assert_eq!(hidden.message.key, unknown.message.key);
    }
    assert!(parse("agent_list", Caller::Ui).is_ok());
    assert!(parse("agent_list", Caller::System).is_ok());
}

#[test]
fn every_command_name_is_area_action() {
    for n in CommandName::ALL {
        assert!(n.as_str().contains('_'), "{}", n.as_str());
    }
}

#[test]
fn names_are_unique_and_match_the_request_constants() {
    let names: BTreeSet<&str> = CommandName::ALL.iter().map(|n| n.as_str()).collect();
    assert_eq!(names.len(), CommandName::ALL.len());
    assert!(names.contains(AppQuit::NAME));
    assert!(names.contains(SettingsGeneralSet::NAME));
    // The required parameters of all commands together; each gets its own.
    let id = OperationId::new();
    let params = json!({
        "op_id": id, "profile_id": id, "group_id": id, "stage_id": id, "profile_ids": [id],
        "enabled": true, "version": "1", "name": "A", "engine": "aliasmode", "patch": {}, "profiles": [],
        "parts": [],
        "tag": "a", "from": "a", "to": "b", "history_id": id, "route_id": id, "route_ids": [id],
        "text": "198.51.100.1:80", "with_password": false, "url": "https://a.example/b",
        "subscription_id": id, "subscription_ids": [id],
        "password": "a", "old": "a", "new": "b", "source": "a", "extension_id": id, "extension_ids": [id], "set_id": id,
        "agent_id": id, "ask_id": id, "is_allowed": true, "remember": "no", "limit": 1,
        "tab_id": "t1", "direction": "back", "keys": "Enter", "options": [], "accept": true,
        "script": "", "reason": "a", "is_taken": true, "preset_id": id,
        "path": "C:/a", "entry": "a", "create": { "name": "A", "engine": "aliasmode" },
    });
    for n in CommandName::ALL {
        let mut params = params.clone();
        if *n == CommandName::RouteCreate {
            // A profile has a kind too, and another one.
            params["kind"] = json!("chain");
            params["hops"] = json!([id, id]);
        }
        if *n == CommandName::PageDrag {
            params["from"] = json!({ "ref": "e1" });
            params["to"] = json!({ "ref": "e2" });
        }
        if *n == CommandName::PageScroll {
            params["to"] = json!("top");
        }
        let kinds = n.schema()["oneOf"].as_array().into_iter().flatten();
        let schemas: Vec<_> = kinds.chain([n.schema()]).collect();
        let is_known = |field: &String| {
            let mut schemas = schemas.iter();
            schemas.any(|schema| schema["properties"].get(field).is_some())
        };
        let fields = params.as_object_mut().unwrap();
        fields.retain(|field, _| is_known(field));
        let cmd = Command::from_json(n.as_str(), params, &Caller::System).unwrap();
        assert_eq!(cmd.name(), *n);
    }
}

#[test]
fn missing_params_are_treated_as_empty_object() {
    assert!(Command::from_json("system_status", json!(null), &Caller::Cli).is_ok());
}

#[test]
fn bad_params_are_validation_errors() {
    let err = Command::from_json(
        "operation_get",
        json!({"op_id": "not-a-uuid"}),
        &Caller::Cli,
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::ValidationError);
}

/// Overlooked, it would be read as all sites.
#[test]
fn a_misspelled_field_is_refused() {
    let clear = json!({ "profile_id": OperationId::new(), "site": ["example.com"] });
    let refused = Command::from_json("cookie_clear", clear, &Caller::Cli).unwrap_err();
    assert_eq!(refused.code, ErrorCode::ValidationError);
    assert_eq!(refused.message.args["detail"], "unknown field `site`");
}

#[test]
fn settings_set_takes_optional_parts() {
    let cmd = Command::from_json(
        "settings_general_set",
        json!({"db": {"backup.daily": false}}),
        &Caller::Cli,
    )
    .unwrap();
    let set = match cmd {
        Command::SettingsGeneralSet(set) => Some(set),
        _ => None,
    }
    .unwrap();
    assert!(set.file.is_none());
    assert_eq!(set.db.unwrap(), json!({"backup.daily": false}));
}

#[test]
fn command_params_round_trip_through_json() {
    let op_id = OperationId::new();
    let cmd = Command::from_json("operation_cancel", json!({"op_id": op_id}), &Caller::Ui).unwrap();
    assert_eq!(cmd.params(), json!({"op_id": op_id}));
}

#[test]
fn replies_and_events_survive_json() {
    let reply = Reply::Started(OperationRef {
        op_id: OperationId::new(),
        already_running: false,
    });
    let back: Reply = serde_json::from_value(serde_json::to_value(&reply).unwrap()).unwrap();
    assert_eq!(back, reply);

    let op_id = OperationId::new();
    let event = CoreEvent::Operation(OperationEvent::Progress(OperationProgress {
        op_id,
        step: StepKind::Shutdown,
        step_index: 1,
        step_count: 2,
        fraction: Some(0.5),
        detail: ProgressDetail::None,
    }));
    let back: CoreEvent = serde_json::from_value(serde_json::to_value(&event).unwrap()).unwrap();
    assert_eq!(back, event);

    assert_eq!(
        serde_json::from_value::<OperationOutcome>(json!("Cancelled")).unwrap(),
        OperationOutcome::Cancelled
    );
}
