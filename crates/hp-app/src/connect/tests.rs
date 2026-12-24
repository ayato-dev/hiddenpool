use super::*;

fn way() -> Way {
    Way {
        address: "http://127.0.0.1:47811/mcp".to_owned(),
        key: "hpmcp_first-key_aB3d".to_owned(),
        program: r"C:\Program Files\HiddenPool\hiddenpool-console.exe".to_owned(),
        args: ["mcp", "--data-dir", r"D:\My data"]
            .map(String::from)
            .into(),
    }
}

/// A person who has every program.
fn somebody() -> (tempfile::TempDir, Places) {
    let home = tempfile::tempdir().unwrap();
    for folder in [
        ".claude",
        "roaming/Claude",
        "local/Packages/Claude_abc/LocalCache/Roaming/Claude",
        ".cursor",
        ".codex",
        ".gemini/antigravity",
        ".config/opencode",
        ".hermes",
        ".openclaw",
    ] {
        fs::create_dir_all(home.path().join(folder)).unwrap();
    }
    let places = Places::inside(home.path());
    (home, places)
}

fn read(home: &tempfile::TempDir, file: &str) -> Value {
    let text = fs::read_to_string(home.path().join(file)).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn every_program_finds_the_way_in_its_own_words() {
    let (home, places) = somebody();
    // Newer versions of Antigravity have an empty file there.
    fs::create_dir_all(home.path().join(".gemini/config")).unwrap();
    fs::write(home.path().join(".gemini/config/mcp_config.json"), "").unwrap();
    let known = Program::ALL
        .into_iter()
        .filter(|one| *one != Program::Other);
    for program in known.clone() {
        assert!(program.is_here(&places), "{program:?}");
        program.connect(&places, &way()).unwrap();
    }
    let bearer = "Bearer hpmcp_first-key_aB3d";
    let code = &read(&home, ".claude.json")["mcpServers"]["hiddenpool"];
    assert_eq!(
        (&code["type"], &code["headers"]["Authorization"]),
        (&json!("http"), &json!(bearer))
    );
    for desktop in [
        "roaming/Claude",
        "local/Packages/Claude_abc/LocalCache/Roaming/Claude",
    ] {
        let desktop = read(&home, &format!("{desktop}/claude_desktop_config.json"));
        let ours = &desktop["mcpServers"]["hiddenpool"];
        assert_eq!(ours["args"][2], r"D:\My data");
        assert_eq!(ours["env"]["HIDDENPOOL_MCP_KEY"], way().key);
    }
    let cursor = &read(&home, ".cursor/mcp.json")["mcpServers"]["hiddenpool"];
    assert_eq!(cursor["url"], way().address);
    let gravity = &read(&home, ".gemini/config/mcp_config.json")["mcpServers"]["hiddenpool"];
    assert_eq!(gravity["serverUrl"], way().address);
    let code = &read(&home, ".config/opencode/opencode.json")["mcp"]["servers"]["hiddenpool"];
    assert_eq!(
        (&code["type"], &code["oauth"]),
        (&json!("remote"), &json!(false))
    );
    let claw = &read(&home, ".openclaw/openclaw.json")["mcp"]["servers"]["hiddenpool"];
    assert_eq!(claw["transport"], "streamable-http");
    let hermes = fs::read_to_string(home.path().join(".hermes/config.yaml")).unwrap();
    assert_eq!(
        hermes,
        format!(
            "mcp_servers:\n  hiddenpool:\n    url: \"{}\"\n    headers:\n      Authorization: \"{bearer}\"\n",
            way().address
        )
    );
    let codex = fs::read_to_string(home.path().join(".codex/config.toml")).unwrap();
    let codex: DocumentMut = codex.parse().unwrap();
    let ours = &codex["mcp_servers"]["hiddenpool"];
    assert_eq!(ours["command"].as_str(), Some(&*way().program));
    assert_eq!(
        ours["env"]["HIDDENPOOL_MCP_KEY"].as_str(),
        Some(&*way().key)
    );

    // Another key takes nothing away, the right one takes only its own.
    for program in known {
        program.disconnect(&places, "zzzz");
        let told = format!("{:?}", program.by_hand(&places, &way()));
        assert!(told.contains("hpmcp_"), "{told}");
    }
    assert!(
        read(&home, ".cursor/mcp.json")
            .to_string()
            .contains("hpmcp_")
    );
    Program::Cursor.disconnect(&places, "aB3d");
    assert!(
        !read(&home, ".cursor/mcp.json")
            .to_string()
            .contains("hiddenpool")
    );
}

#[test]
fn a_program_that_is_not_here_is_not_made_up() {
    let home = tempfile::tempdir().unwrap();
    let places = Places::inside(home.path());
    for program in Program::ALL {
        assert!(!program.is_here(&places), "{program:?}");
        let told = program.connect(&places, &way());
        assert!(matches!(told, Err(NotConnected::NotHere)));
    }
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}

/// Addresses are kept in histories and logs.
#[test]
fn no_key_goes_into_an_address() {
    let home = tempfile::tempdir().unwrap();
    for program in Program::ALL {
        let told = program.by_hand(&Places::inside(home.path()), &way());
        let (ByHand::Command(text) | ByHand::File(_, text) | ByHand::Words(text)) = told;
        let address = text.split("http://").nth(1).unwrap_or_default();
        let address = address.split(['"', ' ', '\n']).next().unwrap();
        assert!(!address.contains("hpmcp_"), "{address}");
    }
}

#[test]
fn what_others_have_written_stays_to_the_letter() {
    let theirs = r#"{
  "zoom": 1.50,
  "big": 123456789012345678901234567890,
  "mcpServers": {
    "mail": { "command": "mail",   "args": [] }
  },
  "after": null
}"#;
    let new = Shape::Cursor.put(theirs, Some(&way())).unwrap();
    for part in [
        "\"zoom\": 1.50",
        "123456789012345678901234567890",
        r#""mail": { "command": "mail",   "args": [] }"#,
    ] {
        assert!(new.contains(part), "{new}");
    }
    assert!(
        new.find("zoom") < new.find("mcpServers") && new.find("hiddenpool") < new.find("after")
    );
    assert_eq!(Shape::Cursor.put(&new, Some(&way())).unwrap(), new);
    let old = Shape::Cursor.put(&new, None).unwrap();
    let same = |text: &str| serde_json::from_str::<Value>(text).unwrap();
    assert_eq!(same(&old), same(theirs));

    let theirs = "# mine\nmodel = \"x\"\n\n[mcp_servers.mail]\ncommand = \"mail\" # keep\n";
    let new = Shape::Codex.put(theirs, Some(&way())).unwrap();
    assert!(new.starts_with(theirs), "{new}");
    assert_eq!(Shape::Codex.put(&new, None).unwrap(), theirs);

    let theirs = "model: x\nmcp_servers: # all of them\n    mail:\n        command: mail # keep\n\n# the look\nskin: dark\n";
    let new = Shape::Hermes.put(theirs, Some(&way())).unwrap();
    assert!(
        new.contains("all of them\n    hiddenpool:\n        url: "),
        "{new}"
    );
    assert!(new.ends_with("    mail:\n        command: mail # keep\n\n# the look\nskin: dark\n"));
    assert_eq!(Shape::Hermes.put(&new, Some(&way())).unwrap(), new);
    assert_eq!(Shape::Hermes.put(&new, None).unwrap(), theirs);
    let alone = Shape::Hermes
        .put("mcp_servers: {}\n", Some(&way()))
        .unwrap();
    assert_eq!(
        Shape::Hermes.put(&alone, None).unwrap(),
        "mcp_servers: {}\n"
    );
}

#[test]
fn what_cannot_be_understood_is_left_alone() {
    let (home, places) = somebody();
    let file = home.path().join(".cursor/mcp.json");
    let theirs = "{\n  // my servers\n  \"mcpServers\": {}\n}";
    fs::write(&file, theirs).unwrap();
    let told = Program::Cursor.connect(&places, &way());
    assert!(matches!(told, Err(NotConnected::Unreadable(at)) if at == file));
    assert_eq!(fs::read_to_string(&file).unwrap(), theirs);
    let left = fs::read_dir(home.path().join(".cursor")).unwrap().count();
    assert_eq!(left, 1);
    assert!(
        Shape::Hermes
            .put("mcp_servers: { a: 1 }\n", Some(&way()))
            .is_err()
    );
    assert!(Shape::Codex.put("[broken", Some(&way())).is_err());
}

#[test]
fn an_old_opencode_is_spoken_to_in_the_old_way() {
    let old = r#"{ "provider": {}, "mcp": { "mail": { "type": "local" } } }"#;
    let new = Shape::OpenCode.put(old, Some(&way())).unwrap();
    let new: Value = serde_json::from_str(&new).unwrap();
    assert_eq!(new["mcp"]["hiddenpool"]["type"], "remote");
    assert!(new["mcp"].get("servers").is_none());
}

#[test]
fn a_program_is_known_by_the_name_of_its_agent() {
    assert_eq!(Program::of("Claude Code 2"), Program::Claude);
    assert_eq!(Program::of("Codex"), Program::Codex);
    assert_eq!(Program::of("ChatGPT Codex"), Program::Codex);
    assert_eq!(Program::of("My helper"), Program::Other);
}
