#![recursion_limit = "256"]

use std::collections::BTreeSet;

use hp_domain::ErrorCode;
use hp_domain::command::app::AppQuit;
use hp_domain::command::settings::SettingsGeneralSet;
use hp_domain::command::{
    Caller, Command, CommandKind, CommandName, OperationOutcome, OperationRef, Reply, Request,
};
use hp_domain::event::{CoreEvent, OperationEvent, OperationProgress, ProgressDetail, StepKind};
use hp_domain::{AgentId, OperationId, UserMessage};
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

#[test]
fn ui_only_commands_are_invisible_to_cli_and_mcp() {
    // M1 has no ui_only commands yet; the rule is tested with the registry's test helper
    let visible =
        CommandName::visible_to_with(&Caller::Cli, |n| n == CommandName::SettingsGeneralSet);
    assert!(!visible.contains(&CommandName::SettingsGeneralSet));
    assert!(
        CommandName::visible_to_with(&Caller::Ui, |n| n == CommandName::SettingsGeneralSet)
            .contains(&CommandName::SettingsGeneralSet)
    );
    let mcp = Caller::Mcp {
        agent_id: AgentId::new(),
        name: "c".into(),
    };
    assert!(
        !CommandName::visible_to_with(&mcp, |n| n == CommandName::AppQuit)
            .contains(&CommandName::AppQuit)
    );
}

#[test]
fn ui_only_command_parses_like_an_unknown_one_for_cli_and_mcp() {
    let is_ui_only = |n| n == CommandName::SettingsGeneralSet;
    let unknown =
        Command::parse_with("nope_nope", json!({}), &Caller::Cli, is_ui_only).unwrap_err();
    let hidden = Command::parse_with("settings_general_set", json!({}), &Caller::Cli, is_ui_only)
        .unwrap_err();
    assert_eq!(hidden.code, unknown.code);
    assert_eq!(hidden.message.key, unknown.message.key);
    assert!(
        Command::parse_with("settings_general_set", json!({}), &Caller::Ui, is_ui_only).is_ok()
    );
    assert!(
        Command::parse_with(
            "settings_general_set",
            json!({}),
            &Caller::System,
            is_ui_only
        )
        .is_ok()
    );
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
    // The required parameters of all commands together; each takes its own.
    let id = OperationId::new();
    let params = json!({
        "op_id": id, "profile_id": id, "group_id": id, "stage_id": id, "profile_ids": [id],
        "enabled": true, "version": "1", "name": "A", "engine": "aliasmode", "patch": {}, "profiles": [],
        "tag": "a", "from": "a", "to": "b", "history_id": id, "route_id": id, "route_ids": [id],
        "text": "198.51.100.1:80", "with_password": false, "url": "https://a.example/b",
        "subscription_id": id, "subscription_ids": [id],
        "password": "a", "old": "a", "new": "b", "source": "a", "extension_id": id, "extension_ids": [id], "set_id": id,
        "agent_id": id, "ask_id": id, "is_allowed": true, "remember": "no", "limit": 1,
        "tab_id": "t1", "direction": "back", "keys": "Enter", "options": [], "accept": true,
        "script": "", "reason": "a", "is_taken": true,
        "path": "C:/a",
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

    let note = CoreEvent::Notification {
        level: hp_domain::event::Level::Warn,
        message: UserMessage {
            key: "k".into(),
            args: std::collections::BTreeMap::default(),
        },
    };
    assert_eq!(
        serde_json::from_value::<CoreEvent>(serde_json::to_value(&note).unwrap()).unwrap(),
        note
    );
    assert_eq!(
        serde_json::from_value::<OperationOutcome>(json!("Cancelled")).unwrap(),
        OperationOutcome::Cancelled
    );
}
