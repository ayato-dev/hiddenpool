use toml_edit::DocumentMut;

use super::*;

const NOWHERE: [PathBuf; 0] = [];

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
    let opencode = "roaming/npm/node_modules/@opencode/cli";
    fs::create_dir_all(home.path().join(opencode)).unwrap();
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
    let ours = ["aB3d".to_owned()];
    for program in known {
        assert_eq!(program.disconnect(&places, "zzzz", &ours), NOWHERE);
        for told in program.by_hand(&places, &way()) {
            assert!(told.text.contains("hpmcp_"), "{told:?}");
        }
    }
    assert!(
        read(&home, ".cursor/mcp.json")
            .to_string()
            .contains("hpmcp_")
    );
    assert_eq!(Program::Cursor.disconnect(&places, "aB3d", &[]), NOWHERE);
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
        let told = program.connect(&places, &way()).unwrap_err();
        assert!(matches!(told.why, Trouble::NotHere));
    }
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}

/// Addresses are kept in histories and logs.
#[test]
fn no_key_goes_into_an_address() {
    let home = tempfile::tempdir().unwrap();
    for program in Program::ALL {
        for told in program.by_hand(&Places::inside(home.path()), &way()) {
            let address = told.text.split("http://").nth(1).unwrap_or_default();
            let address = address.split(['"', ' ', '\n']).next().unwrap();
            assert!(!address.contains("hpmcp_"), "{address}");
        }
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
    let told = Program::Cursor.connect(&places, &way()).unwrap_err();
    assert!(matches!(told.why, Trouble::Unreadable(at) if at == file));
    assert_eq!(fs::read_to_string(&file).unwrap(), theirs);
    let left = fs::read_dir(home.path().join(".cursor")).unwrap().count();
    assert_eq!(left, 1);
    for theirs in [
        "mcp_servers: { a: 1 }\n",
        "mcp_servers:\n- name: mail\n",
        "mcp_servers:\n  hiddenpool: { url: x }\n",
        "{ mcp_servers: {} }\n",
    ] {
        assert!(Shape::Hermes.put(theirs, Some(&way())).is_err(), "{theirs}");
    }
    assert!(Shape::Codex.put("[broken", Some(&way())).is_err());
}

/// The first `OpenCode` does not start with the words of the second.
#[test]
fn opencode_is_spoken_to_in_the_words_of_its_edition() {
    let first = "{ \"mcp\": { \"mail\": { \"type\": \"local\", \"command\": [\"mail\"] } } }";
    let second = "{ \"mcp\": { \"servers\": { \"mail\": { \"type\": \"local\" } } } }";
    let by_provider = "{ \"provider\": { \"local\": {} } }";
    // What was put there by itself tells nothing when something else does.
    let guessed = "{ \"mcp\": { \"servers\": { \"hiddenpool\": { \"type\": \"remote\" } } } }";
    let npm = "roaming/npm/node_modules";
    for (settings, package, is_first) in [
        (first, None, true),
        (first, Some("@opencode/cli"), true),
        (second, None, false),
        (by_provider, None, true),
        ("{}", Some("opencode-ai"), true),
        ("", Some("@opencode/cli"), false),
        (guessed, Some("opencode-ai"), true),
        (guessed, None, false),
    ] {
        let (home, places) = somebody();
        let file = home.path().join(".config/opencode/opencode.json");
        fs::write(&file, settings).unwrap();
        if let Some(package) = package {
            fs::create_dir_all(home.path().join(npm).join(package)).unwrap();
        }
        Program::OpenCode.connect(&places, &way()).unwrap();
        let new = read(&home, ".config/opencode/opencode.json");
        let place = if is_first {
            &new["mcp"]
        } else {
            &new["mcp"]["servers"]
        };
        assert_eq!(place["hiddenpool"]["url"], way().address, "{new}");
        assert_eq!(new["mcp"].get("servers").is_none(), is_first, "{new}");
        assert_eq!(new.to_string().matches("hiddenpool").count(), 1, "{new}");
    }
}

#[test]
fn a_person_chooses_when_nobody_knows_the_edition_of_opencode() {
    let (home, places) = somebody();
    let file = home.path().join(".config/opencode/opencode.json");
    let theirs = "{ \"theme\": \"system\" }";
    fs::write(&file, theirs).unwrap();
    let told = Program::OpenCode.connect(&places, &way()).unwrap_err();
    assert!(matches!(told.why, Trouble::Unclear));
    assert_eq!(fs::read_to_string(&file).unwrap(), theirs);
    let versions: Vec<_> = told.by_hand.iter().map(|recipe| recipe.version).collect();
    assert_eq!(versions, [Some("OpenCode 1"), Some("OpenCode 2")]);
    let texts = told.by_hand.iter();
    let mut texts = texts.map(|recipe| serde_json::from_str::<Value>(&recipe.text).unwrap());
    let (first, second) = (texts.next().unwrap(), texts.next().unwrap());
    assert_eq!(first["mcp"]["hiddenpool"]["url"], way().address);
    assert_eq!(second["mcp"]["servers"]["hiddenpool"]["url"], way().address);
    // Whoever asks for the text gets the same.
    assert_eq!(Program::OpenCode.by_hand(&places, &way()), told.by_hand);
}

/// Of two files one cannot be changed, and it is the one the person hears about.
#[test]
fn what_is_left_to_do_is_about_the_file_that_failed() {
    let (home, places) = somebody();
    let desktop = home
        .path()
        .join("roaming/Claude/claude_desktop_config.json");
    fs::write(&desktop, "{ // mine\n}").unwrap();
    let told = Program::Claude.connect(&places, &way()).unwrap_err();
    assert!(matches!(told.why, Trouble::Unreadable(at) if at == desktop));
    assert_eq!(told.by_hand.len(), 1);
    let recipe = &told.by_hand[0];
    assert_eq!(recipe.spot, Spot::File(desktop));
    assert!(
        recipe.text.contains("HIDDENPOOL_MCP_KEY"),
        "{}",
        recipe.text
    );
    // The others have the new key all the same.
    for file in [
        ".claude.json",
        "local/Packages/Claude_abc/LocalCache/Roaming/Claude/claude_desktop_config.json",
    ] {
        assert!(read(&home, file).to_string().contains(&way().key), "{file}");
    }
}

/// The person has put the entry into a file with comments themselves, or has made another key and has
/// not told the program about it.
#[test]
fn an_entry_that_stays_is_told() {
    let (home, places) = somebody();
    let by_hand = |file: &str, text: String| {
        let file = home.path().join(file);
        fs::write(&file, &text).unwrap();
        (file, text)
    };
    let Way { key, .. } = way();
    let cursor =
        r#""mcpServers": { "hiddenpool": { "headers": { "Authorization": "Bearer KEY" } } }"#;
    let cursor = cursor.replace("KEY", &key);
    let codex = "[mcp_servers.hiddenpool]\ncommand = \"x\"\n\n[mcp_servers.hiddenpool.env]\n";
    let codex = format!("{codex}HIDDENPOOL_MCP_KEY = \"{key}\"\n");
    let hermes = "mcp_servers:\n  hiddenpool:\n    headers:\n      Authorization: \"Bearer ";
    let hermes = format!("{hermes}{key}\"\n");
    let commented = by_hand(".cursor/mcp.json", format!("{{ // mine\n{cursor} }}"));
    assert_eq!(
        Program::Cursor.disconnect(&places, "aB3d", &[]),
        [&*commented.0]
    );
    assert_eq!(fs::read_to_string(&commented.0).unwrap(), commented.1);
    for (program, file, text) in [
        (
            Program::Cursor,
            ".cursor/mcp.json",
            format!("{{ {cursor} }}"),
        ),
        (Program::Codex, ".codex/config.toml", codex),
        (Program::Hermes, ".hermes/config.yaml", hermes),
    ] {
        let (file, text) = by_hand(file, text);
        assert_eq!(program.disconnect(&places, "zZ9x", &[]), [&*file]);
        // It is the entry of another agent of the same program.
        let others = ["aB3d".to_owned()];
        assert_eq!(program.disconnect(&places, "zZ9x", &others), NOWHERE);
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
    }
    // What the person has talked about with the program is no entry.
    let talk = format!("{{ \"history\": [\"what is {key}?\"], \"mcpServers\": {{}} }}");
    by_hand(".claude.json", talk);
    assert_eq!(Program::Claude.disconnect(&places, "zZ9x", &[]), NOWHERE);
}

/// The program was moved to another folder with everything that is in it.
#[test]
fn a_program_that_starts_ours_finds_it_in_its_new_place() {
    let (home, places) = somebody();
    let [old, new] = ["old", "new"].map(|name| home.path().join(name).display().to_string());
    let from = |program: &str, key: &str| Way {
        program: program.to_owned(),
        key: key.to_owned(),
        ..way()
    };
    let desktop = "roaming/Claude/claude_desktop_config.json";
    for (program, shape, file) in [
        (Program::Claude, Shape::ClaudeDesktop, desktop),
        (Program::Codex, Shape::Codex, ".codex/config.toml"),
    ] {
        let file = home.path().join(file);
        program.connect(&places, &from(&old, &way().key)).unwrap();
        let before = fs::read_to_string(&file).unwrap();
        let lead = |hint: &str| {
            program.lead_again(&places, hint, |key| from(&new, key));
            fs::read_to_string(&file).unwrap()
        };
        // It is an agent of somebody else's data.
        assert_eq!(lead("zZ9x"), before);
        // Another copy of the program with the same data.
        fs::write(&old, "").unwrap();
        assert_eq!(lead("aB3d"), before);
        fs::remove_file(&old).unwrap();
        let after = lead("aB3d");
        assert_eq!(shape.program(&after), Some(PathBuf::from(&new)));
        assert_eq!(keys(&after).collect::<Vec<_>>(), [way().key]);
    }
}

/// Claude Code does not take a second server with the same name.
#[test]
fn a_command_for_the_terminal_takes_the_old_entry_away_first() {
    let (_home, places) = somebody();
    let command = || {
        let recipes = Program::Claude.by_hand(&places, &way());
        let spots: Vec<_> = recipes.iter().map(|recipe| recipe.spot.clone()).collect();
        assert!(
            matches!(spots[..], [Spot::Terminal, Spot::File(_), Spot::File(_)]),
            "{spots:?}"
        );
        recipes[0].text.clone()
    };
    let add = command();
    assert!(
        add.starts_with("claude mcp add ") && add.lines().count() == 1,
        "{add}"
    );
    Program::Claude.connect(&places, &way()).unwrap();
    let again = format!("claude mcp remove --scope user hiddenpool\n{add}");
    assert_eq!(command(), again);
}

#[test]
fn a_program_is_known_by_the_name_of_its_agent() {
    assert_eq!(Program::of("Claude Code 2"), Program::Claude);
    assert_eq!(Program::of("Codex"), Program::Codex);
    assert_eq!(Program::of("ChatGPT Codex"), Program::Codex);
    assert_eq!(Program::of("My helper"), Program::Other);
}

/// Every kind of file as Windows writes it, with what a person has added to our entry since it was
/// put there.
#[test]
fn another_key_changes_nothing_but_the_key() {
    let cursor = r#"{
    "mcpServers": {
        "mail": {
            "command": "npx",
            "args": ["-y", "mail-mcp"]
        },
        "hiddenpool": {
            "url": "http://127.0.0.1:47811/mcp",
            "headers": { "Authorization": "Bearer hpmcp_old-key_zZ9x", "X-Team": "ads" },

            "disabled": false,
            "autoApprove": ["profile_list", "proxy_list"]
        }
    },
    "zoom": 1.50
}
"#;
    let codex = r#"# What I use every day
model = "gpt-5"

# My browsers
[mcp_servers.hiddenpool]
command = 'C:\Program Files\HiddenPool\hiddenpool-console.exe' # for everybody here
args = [
    "mcp",
    "--data-dir", # the second disk
    'D:\My data',
]
startup_timeout_sec = 30 # slow after a start of Windows
env = { HIDDENPOOL_MCP_KEY = "hpmcp_old-key_zZ9x", RUST_LOG = "info" } # not for others

[mcp_servers.hiddenpool.tools.profile_launch]
approval_mode = "approve"

[mcp_servers.mail]
command = "mail"
"#;
    // As Codex itself writes it.
    let codex_apart = r#"[mcp_servers.hiddenpool]
args = ["mcp", "--data-dir", 'D:\My data']
command = 'C:\Program Files\HiddenPool\hiddenpool-console.exe'
enabled = true

[mcp_servers.hiddenpool.env]
# from the page of agents
HIDDENPOOL_MCP_KEY = "hpmcp_old-key_zZ9x"
RUST_LOG = "info"
"#;
    let hermes = r#"model: hermes-4 # the large one
mcp_servers:
  # letters
  mail:
    command: mail

  "hiddenpool":   # my browsers
    # the port from the settings
    url: "http://127.0.0.1:47811/mcp" # do not change
    timeout: 120
    headers:
      X-Team: ads
      Authorization: "Bearer hpmcp_old-key_zZ9x"   # the key
    tools:
      include:
      - profile_list
# the look
skin: dark
"#;
    let files = [
        (Shape::Cursor, cursor),
        (Shape::Codex, codex),
        (Shape::Codex, codex_apart),
        (Shape::Hermes, hermes),
    ];
    for (shape, theirs) in files {
        for theirs in [theirs.to_owned(), theirs.replace('\n', "\r\n")] {
            let new = shape.put(&theirs, Some(&way())).unwrap();
            assert_eq!(new, theirs.replace("old-key_zZ9x", "first-key_aB3d"));
            assert_eq!(shape.put(&new, Some(&way())).unwrap(), new);
        }
    }
}

#[test]
fn a_new_entry_ends_its_lines_and_steps_as_the_file_does() {
    let cursor = "{\r\n\t\"mcpServers\": {\r\n\t\t\"mail\": {}\r\n\t}\r\n}";
    let codex = "model = \"gpt-5\" # mine\r\n";
    let hermes = "mcp_servers:\r\n    mail:\r\n        command: mail\r\n";
    let files = [
        (Shape::Cursor, cursor),
        (Shape::Codex, codex),
        (Shape::Hermes, hermes),
    ];
    for (shape, theirs) in files {
        let new = shape.put(theirs, Some(&way())).unwrap();
        assert!(new.contains("first-key"), "{new}");
        let alone = new.replace("\r\n", "");
        assert!(!alone.contains(['\r', '\n']), "{new:?}");
        assert_eq!(shape.put(&new, None).unwrap(), theirs);
    }
    let new = Shape::Cursor.put(cursor, Some(&way())).unwrap();
    let ours = ",\r\n\t\t\"hiddenpool\": {\r\n\t\t\t\"url\": ";
    assert!(new.contains(&format!("\"mail\": {{}}{ours}")), "{new}");
}

/// A comment may stand at the edge in the middle of a table, and the last line may have no end.
#[test]
fn a_comment_does_not_end_a_table_of_yaml() {
    let theirs = "mcp_servers:\n  hiddenpool:\n# the old one\n    url: 'http://127.0.0.1:1/mcp' # mine\n    headers: {}";
    let new = Shape::Hermes.put(theirs, Some(&way())).unwrap();
    let Way { address, key, .. } = way();
    assert_eq!(
        new,
        format!(
            "mcp_servers:\n  hiddenpool:\n# the old one\n    url: \"{address}\" # mine\n    \
             headers:\n      Authorization: \"Bearer {key}\"\n"
        )
    );
}

/// It was put there by hand and starts the program, and now it goes to an address.
#[test]
fn an_entry_has_one_way_in() {
    let cursor = r#"{ "mcpServers": { "hiddenpool": {
        "command": "hiddenpool-console", "args": ["mcp"], "disabled": false } } }"#;
    let new = Shape::Cursor.put(cursor, Some(&way())).unwrap();
    let new: Value = serde_json::from_str(&new).unwrap();
    let ours = &new["mcpServers"]["hiddenpool"];
    assert_eq!(
        (&ours["command"], &ours["args"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(ours["url"], way().address);
    assert_eq!(ours["disabled"], false);

    let hermes = "mcp_servers:\n  hiddenpool:\n    command: hiddenpool-console\n    args:\n    - mcp\n    timeout: 9\n";
    let new = Shape::Hermes.put(hermes, Some(&way())).unwrap();
    assert!(!new.contains("command") && !new.contains("- mcp"), "{new}");
    assert!(
        new.contains("    timeout: 9\n") && new.contains("    url: "),
        "{new}"
    );

    let codex =
        "[mcp_servers.hiddenpool]\nurl = \"http://127.0.0.1:1/mcp\"\ntool_timeout_sec = 9\n";
    let new = Shape::Codex.put(codex, Some(&way())).unwrap();
    assert!(
        !new.contains("url") && new.contains("tool_timeout_sec = 9\n"),
        "{new}"
    );
}
