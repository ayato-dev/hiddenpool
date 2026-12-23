//! Programs people have agents in, and what each of them wants to be told. The ways of others
//! change: when one does, its recipe is here.

use gpui_kit::{AnyElement, App, IntoElement as _, Pixels, SharedString};
use hp_domain::command::agents::AgentListOutput;
use hp_ui::components::tile::Tile;
use hp_ui::{Logo, LogoPicture};
use serde_json::json;

use self::files::{CLAUDE_FILE, CODEX_FILE, CURSOR_FILE, VS_CODE_FILE};
use crate::ui::i18n;
use crate::ui::section::Section;

const KEY_ENV: &str = crate::mcp::KEY_ENV;

/// Where the programs keep their settings.
#[cfg(windows)]
mod files {
    pub const CLAUDE_FILE: &str = r"%APPDATA%\Claude\claude_desktop_config.json";
    pub const CURSOR_FILE: &str = r"%USERPROFILE%\.cursor\mcp.json";
    pub const VS_CODE_FILE: &str = r"%APPDATA%\Code\User\mcp.json";
    pub const CODEX_FILE: &str = r"%USERPROFILE%\.codex\config.toml";
}

/// Where the programs keep their settings. Finder goes there with `Cmd+Shift+G`.
#[cfg(target_os = "macos")]
mod files {
    pub const CLAUDE_FILE: &str = "~/Library/Application Support/Claude/claude_desktop_config.json";
    pub const CURSOR_FILE: &str = "~/.cursor/mcp.json";
    pub const VS_CODE_FILE: &str = "~/Library/Application Support/Code/User/mcp.json";
    pub const CODEX_FILE: &str = "~/.codex/config.toml";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    ClaudeCode,
    ClaudeDesktop,
    Cursor,
    VsCode,
    Codex,
    Other,
}

/// What to do with the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    /// The key of the text that says where to put it.
    pub place: &'static str,
    /// The file, where there is one.
    pub file: Option<&'static str>,
    pub text: String,
}

impl Program {
    pub const ALL: [Self; 6] = [
        Self::ClaudeCode,
        Self::ClaudeDesktop,
        Self::Cursor,
        Self::VsCode,
        Self::Codex,
        Self::Other,
    ];

    pub fn name(self, cx: &App) -> SharedString {
        match self {
            Self::ClaudeCode => "Claude Code".into(),
            Self::ClaudeDesktop => "Claude Desktop".into(),
            Self::Cursor => "Cursor".into(),
            Self::VsCode => "VS Code".into(),
            Self::Codex => "Codex".into(),
            Self::Other => i18n::text("agents.other", cx),
        }
    }

    /// The logo of the program; a robot for those nobody knows.
    pub fn picture(self, size: Pixels) -> AnyElement {
        let logo = match self {
            Self::ClaudeCode | Self::ClaudeDesktop => Logo::Claude,
            Self::Cursor => Logo::Cursor,
            Self::VsCode => Logo::VsCode,
            Self::Codex => Logo::OpenAi,
            Self::Other => {
                let (icon, tone) = Section::Agents.sign();
                return Tile::new(icon, tone).size(size).into_any_element();
            }
        };
        LogoPicture::new(logo, size).plate().into_any_element()
    }

    /// Agents are called after their program, unless the person has renamed them.
    pub fn of(name: &str) -> Self {
        let known = [
            ("Claude Code", Self::ClaudeCode),
            ("Claude Desktop", Self::ClaudeDesktop),
            ("Cursor", Self::Cursor),
            ("VS Code", Self::VsCode),
            ("Codex", Self::Codex),
        ];
        let found = known.iter().find(|(program, _)| name.starts_with(program));
        found.map_or(Self::Other, |(_, program)| *program)
    }

    pub fn recipe(self, door: &AgentListOutput, key: &str) -> Recipe {
        let address = format!("http://127.0.0.1:{}/mcp", door.port);
        let bearer = format!("Bearer {key}");
        let mut args = vec!["mcp"];
        if let Some(folder) = &door.data_dir {
            args.extend(["--data-dir", folder]);
        }
        let file = |file, text| Recipe {
            place: "agents.recipe.file",
            file: Some(file),
            text,
        };
        let pretty = |value: serde_json::Value| format!("{value:#}");
        match self {
            Self::ClaudeCode => Recipe {
                place: "agents.recipe.terminal",
                file: None,
                text: format!(
                    "claude mcp add --scope user --transport http hiddenpool {address} \
                     --header \"Authorization: {bearer}\""
                ),
            },
            Self::ClaudeDesktop => file(
                CLAUDE_FILE,
                pretty(json!({ "mcpServers": { "hiddenpool": {
                    "command": door.program,
                    "args": args,
                    "env": { KEY_ENV: key },
                } } })),
            ),
            Self::Cursor => file(
                CURSOR_FILE,
                pretty(json!({ "mcpServers": { "hiddenpool": {
                    "url": address,
                    "headers": { "Authorization": bearer },
                } } })),
            ),
            Self::VsCode => file(
                VS_CODE_FILE,
                pretty(json!({ "servers": { "hiddenpool": {
                    "type": "http",
                    "url": address,
                    "headers": { "Authorization": bearer },
                } } })),
            ),
            Self::Codex => {
                // In single quotes TOML takes the backslashes of a path as they are.
                let args: Vec<String> = args.iter().map(|arg| format!("'{arg}'")).collect();
                let text = format!(
                    "[mcp_servers.hiddenpool]\ncommand = '{}'\nargs = [{}]\n\
                     env = {{ {KEY_ENV} = '{key}' }}",
                    door.program,
                    args.join(", ")
                );
                file(CODEX_FILE, text)
            }
            Self::Other => Recipe {
                place: "agents.recipe.other",
                file: None,
                text: format!("{address}\nAuthorization: {bearer}"),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use hp_domain::agent::Door;

    use super::*;

    fn door() -> AgentListOutput {
        AgentListOutput {
            door: Door::Open { problem: None },
            port: 47811,
            program: r"C:\Program Files\HiddenPool\hiddenpool-console.exe".to_owned(),
            data_dir: Some(r"D:\My data".to_owned()),
            agents: Vec::new(),
            asks: Vec::new(),
        }
    }

    #[test]
    fn a_program_is_known_by_the_name_of_its_agent() {
        assert_eq!(Program::of("Claude Code 2"), Program::ClaudeCode);
        assert_eq!(Program::of("My helper"), Program::Other);
    }

    #[test]
    fn a_recipe_can_be_pasted_as_it_is() {
        let door = door();
        for program in [Program::ClaudeDesktop, Program::Cursor, Program::VsCode] {
            let text = program.recipe(&door, "hpmcp_k").text;
            let read: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert!(read.to_string().contains("hpmcp_k"), "{text}");
        }
        let desktop = Program::ClaudeDesktop.recipe(&door, "hpmcp_k").text;
        let desktop: serde_json::Value = serde_json::from_str(&desktop).unwrap();
        let ours = &desktop["mcpServers"]["hiddenpool"];
        assert_eq!(ours["command"], *door.program);
        assert_eq!(ours["args"], json!(["mcp", "--data-dir", r"D:\My data"]));
        let codex = Program::Codex.recipe(&door, "hpmcp_k").text;
        assert!(codex.contains(r"command = 'C:\Program Files\HiddenPool\hiddenpool-console.exe'"));
    }

    /// Addresses are kept in histories and logs.
    #[test]
    fn no_key_goes_into_an_address() {
        for program in Program::ALL {
            let text = program.recipe(&door(), "hpmcp_k").text;
            let address = text.split("http://").nth(1).unwrap_or_default();
            let address = address.split(['"', ' ', '\n']).next().unwrap();
            assert!(!address.contains("hpmcp_"), "{address}");
        }
    }
}
