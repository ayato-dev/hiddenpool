//! The page of agents as a person uses it, with an agent that really comes in.
#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use gpui_kit::{Modifiers, TestAppContext};
use hp_domain::ProfileId;
use hp_domain::agent::{Area, Door, Rights, Rule};
use hp_domain::command::agents::{AgentCreate, AgentJournal, AgentList, NewKey};
use hp_domain::command::profiles::ProfileCreate;
use hp_domain::command::settings::SettingsGeneralSet;
use hp_domain::profile::AgentName;
use rmcp::ServiceExt as _;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use crate::ui::Ui;
use crate::ui::section::Section;
use crate::ui::testing::Page;

/// Tests run side by side, and each needs a port of its own.
fn take_a_free_port(page: &mut Page) {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    page.ask(SettingsGeneralSet {
        db: Some(json!({ "mcp.port": port })),
        file: None,
    });
}

/// An agent asks to empty the bin. Tells whether it was allowed to.
fn wants_to_empty_the_bin(page: &mut Page, key: String) -> JoinHandle<bool> {
    calls(page, key, "trash_empty", &json!({}))
}

/// Tells whether the agent was allowed to.
fn calls(page: &mut Page, key: String, tool: &'static str, params: &Value) -> JoinHandle<bool> {
    let params = params.as_object().unwrap().clone();
    let port = page.ask(AgentList {}).port;
    let asks = async move {
        let address = format!("http://127.0.0.1:{port}/mcp");
        let config = StreamableHttpClientTransportConfig::with_uri(address).auth_header(key);
        let transport = StreamableHttpClientTransport::from_config(config);
        let client = ().serve(transport).await.unwrap();
        let request = CallToolRequestParams::new(tool).with_arguments(params);
        let told = client.call_tool(request).await;
        told.is_ok_and(|told| told.is_error != Some(true))
    };
    let asked = page.spawn(asks);
    page.settle();
    asked
}

fn let_in(page: &mut Page, name: &str) -> NewKey {
    let key = page.ask(AgentCreate {
        name: AgentName::new(name).unwrap(),
        rights: Rights::default(),
    });
    page.settle();
    key
}

#[gpui_kit::test]
fn a_person_lets_an_agent_in_and_shows_it_out(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    take_a_free_port(&mut page);
    page.go_to(Section::Agents);
    page.click("add-agent");
    page.click("copy-cursor");
    assert!(page.has_dialog(), "it is told how to connect");
    page.click("recipe-done");
    page.click("copy-cursor");
    page.click("recipe-done");
    let list = page.ask(AgentList {});
    let names: Vec<_> = list
        .agents
        .iter()
        .map(|agent| agent.name.to_string())
        .collect();
    assert_eq!(names, ["Cursor", "Cursor 2"]);
    assert_eq!(list.door, Door::Open { problem: None });

    page.press("escape");
    page.press("end");
    page.press("enter");
    page.click("agent-delete");
    page.click("confirm-yes");
    let left = page.ask(AgentList {}).agents;
    assert_eq!(left.len(), 1);
    // With the keyboard as well.
    page.press("escape");
    page.press("home");
    page.press("delete");
    page.click("confirm-yes");
    assert_eq!(page.ask(AgentList {}).agents, []);
}

#[gpui_kit::test]
fn one_press_connects_a_program_and_another_takes_it_away(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    take_a_free_port(&mut page);
    let folder = page.home().join(".cursor");
    std::fs::create_dir_all(&folder).unwrap();
    let theirs = r#"{ "mcpServers": { "mail": { "command": "mail" } } }"#;
    std::fs::write(folder.join("mcp.json"), theirs).unwrap();
    let settings = || std::fs::read_to_string(folder.join("mcp.json")).unwrap();

    page.go_to(Section::Agents);
    page.click("add-agent");
    page.click("join-cursor");
    let list = page.ask(AgentList {});
    assert_eq!(list.agents.len(), 1);
    let first = settings();
    assert!(
        !page.has_dialog() && first.contains(&list.agents[0].hint),
        "{first}"
    );
    assert!(first.contains(r#""mail": { "command": "mail" }"#));

    // The same agent with another key.
    page.click("agent-again");
    let list = page.ask(AgentList {});
    assert_eq!(list.agents.len(), 1);
    assert!(settings() != first && settings().contains(&list.agents[0].hint));

    page.click("agent-delete");
    page.click("confirm-yes");
    assert!(!settings().contains("hiddenpool") && settings().contains("mail"));

    // What cannot be read is left alone, and the person gets the text.
    let theirs = "{ // mine\n}";
    std::fs::write(folder.join("mcp.json"), theirs).unwrap();
    page.click("add-agent");
    page.click("join-cursor");
    assert!(page.has_dialog());
    assert_eq!(settings(), theirs);
}

/// A file with comments is not ours to change.
#[gpui_kit::test]
fn a_person_hears_where_an_entry_stays(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    take_a_free_port(&mut page);
    let folder = page.home().join(".cursor");
    std::fs::create_dir_all(&folder).unwrap();
    page.go_to(Section::Agents);
    page.click("add-agent");
    page.click("copy-cursor");
    page.click("recipe-copy");
    let copied = page.window.read_from_clipboard();
    let ours = copied.and_then(|item| item.text()).unwrap();
    std::fs::write(folder.join("mcp.json"), format!("// mine\n{ours}")).unwrap();
    page.click("recipe-done");
    page.press("escape");
    page.press("home");
    page.press("delete");
    let before = page.toasts();
    page.click("confirm-yes");
    assert_eq!(page.toasts(), before + 1);
}

/// Nothing on this computer tells which version it is.
#[gpui_kit::test]
fn a_person_gets_a_text_for_each_version_of_opencode(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    take_a_free_port(&mut page);
    let folder = page.home().join(".config/opencode");
    std::fs::create_dir_all(&folder).unwrap();
    page.go_to(Section::Agents);
    page.click("add-agent");
    page.click("join-opencode");
    assert!(page.has_dialog() && !folder.join("opencode.json").exists());
    let copied = |button| {
        page.click(button);
        let copied = page.window.read_from_clipboard();
        copied.and_then(|item| item.text()).unwrap()
    };
    let texts = ["recipe-copy-0", "recipe-copy-1"].map(copied);
    assert!(!texts[0].contains("servers") && texts[1].contains("servers"));
}

/// Both presses come before the core has answered.
#[gpui_kit::test]
fn a_second_press_does_not_let_in_a_second_agent(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    take_a_free_port(&mut page);
    let folder = page.home().join(".cursor");
    std::fs::create_dir_all(&folder).unwrap();
    let press_twice = |page: &mut Page, button: &'static str| {
        page.window.update(|window, _| window.refresh());
        page.window.run_until_parked();
        let place = page.window.debug_bounds(button).unwrap().center();
        page.window.simulate_click(place, Modifiers::default());
        page.window.simulate_click(place, Modifiers::default());
        page.settle();
    };
    page.go_to(Section::Agents);
    page.click("add-agent");
    press_twice(&mut page, "join-cursor");
    let agents = page.ask(AgentList {}).agents;
    assert_eq!(agents.len(), 1);
    // The window about it is open already, and its program has the key that is good.
    press_twice(&mut page, "agent-again");
    let agents = page.ask(AgentList {}).agents;
    let settings = std::fs::read_to_string(folder.join("mcp.json")).unwrap();
    assert!(settings.contains(&agents[0].hint));

    page.press("escape");
    page.click("add-agent");
    press_twice(&mut page, "copy-codex");
    assert_eq!(page.ask(AgentList {}).agents.len(), 2);
}

#[gpui_kit::test]
fn the_door_is_told_to_be_closed_when_it_is(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    take_a_free_port(&mut page);
    let_in(&mut page, "Claude Code");
    page.window.update(|_, cx| super::stop_all(cx));
    page.window.run_until_parked();
    assert_eq!(page.toasts(), 0);
    page.settle();
    assert_eq!(page.toasts(), 1);
    assert_eq!(page.ask(AgentList {}).door, Door::Closed);
}

/// The core has not answered to the first change yet when the second one is made.
#[gpui_kit::test]
fn quick_changes_of_rights_do_not_undo_each_other(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    take_a_free_port(&mut page);
    let id = let_in(&mut page, "Claude Code").agent.id;
    let areas = [Area::Scripts, Area::Cookies];
    page.window.update(|_, cx| {
        let agents = Ui::global(cx).agents.clone();
        agents.update(cx, |agents, cx| {
            for area in areas {
                agents.give(id, move |rights| rights.with(area, Rule::Deny), cx);
            }
        });
    });
    page.settle();
    let rights = &page.ask(AgentList {}).agents[0].rights;
    assert_eq!(areas.map(|area| rights.rule(area)), [Rule::Deny; 2]);
}

#[gpui_kit::test]
fn a_person_decides_what_an_agent_may_do(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    take_a_free_port(&mut page);
    let_in(&mut page, "Claude Code");
    page.go_to(Section::Agents);
    page.press("home");
    page.press("enter");
    let rights = |page: &mut Page| page.ask(AgentList {}).agents[0].rights.clone();
    let modes = ["agent-mode-0", "agent-mode-1", "agent-mode-2"];
    for (mode, rule) in modes.into_iter().zip(Rule::ALL) {
        page.click(mode);
        assert_eq!(rights(&mut page), Rights::all(rule));
    }
    // Back to what is advised, and one of them otherwise.
    page.click("agent-mode-3");
    assert_eq!(rights(&mut page), Rights::default());
    page.click("edit");
    page.press("end");
    page.press("enter");
    let own = Rights::default().with(Area::Edit, Rule::Deny);
    assert_eq!(rights(&mut page), own);
}

/// Windows keeps the words of a notice for days in a file anybody can read.
#[gpui_kit::test]
fn a_notice_of_the_system_names_only_what_the_journal_keeps(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    take_a_free_port(&mut page);
    let key = let_in(&mut page, "Claude Code").key;
    let (open, sealed) = (page.create("Shop", 1).remove(0).id, page.sealed("Source"));
    let guest = json!({ "name": "Guest", "engine": "aliasmode", "kind": "disposable" });
    let guest: ProfileCreate = serde_json::from_value(guest).unwrap();
    let guest = page.ask(guest).profiles.remove(0).id;
    page.window.update(|_, cx| {
        cx.set_app_identity("hiddenpool", "HiddenPool");
        cx.global_mut::<Ui>().headless = false;
    });
    page.window.deactivate_window();
    let mut notice = |ids: &[ProfileId]| {
        let params = json!({ "profile_ids": ids });
        let asked = calls(&mut page, key.clone(), "profile_trash", &params);
        let told = page.window.delivered_system_notifications().remove(0).body;
        page.click("ask-no");
        assert!(!page.wait(asked));
        // Nobody waits for an answer any more.
        assert_eq!(page.window.delivered_system_notifications().len(), 0);
        told.to_string()
    };
    let names = ["Shop", "Source", "Guest"];
    assert!(notice(&[open]).contains("Shop"));
    for ids in [
        vec![sealed],
        vec![guest],
        vec![open, sealed],
        vec![ProfileId::new()],
    ] {
        let told = notice(&ids);
        assert!(!names.iter().any(|name| told.contains(name)), "{told}");
    }
    // Whoever repeats what was refused is in the bar, and nobody is called for it.
    let params = json!({ "profile_ids": [open] });
    let asked = calls(&mut page, key, "profile_trash", &params);
    assert_eq!(page.window.delivered_system_notifications().len(), 0);
    page.click("ask-no");
    assert!(!page.wait(asked));
}

#[gpui_kit::test]
fn a_question_of_an_agent_is_answered_on_any_page(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    take_a_free_port(&mut page);
    let key = let_in(&mut page, "Claude Code").key;
    // The person is among their profiles, and nothing opens by itself.
    let asked = wants_to_empty_the_bin(&mut page, key.clone());
    assert!(!page.has_dialog());
    page.click("ask-no");
    assert!(!page.wait(asked));

    let asked = wants_to_empty_the_bin(&mut page, key);
    page.click("ask-details");
    assert!(page.has_dialog());
    page.click("ask-details-yes");
    assert!(page.wait(asked));
    assert_eq!(page.ask(AgentList {}).asks, []);
    let journal = page.ask(AgentJournal {
        agent_id: None,
        before: None,
        limit: 10,
    });
    assert_eq!(journal.len(), 2);

    page.go_to(Section::Agents);
    page.click("agents-journal");
    page.press("home");
    page.press("enter");
    page.click("journal-clear");
    page.click("confirm-yes");
    let empty = AgentJournal {
        agent_id: None,
        before: None,
        limit: 10,
    };
    assert_eq!(page.ask(empty), []);
}
