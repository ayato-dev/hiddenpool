//! Programs with agents, as a person sees them.

use gpui_kit::{AnyElement, App, IntoElement as _, Pixels, SharedString};
use hp_domain::command::agents::AgentListOutput;
use hp_platform::paths::data_dir_arguments;
use hp_ui::components::tile::Tile;
use hp_ui::{Logo, LogoPicture};

use crate::connect::{Program, Way};
use crate::ui::i18n;
use crate::ui::section::Section;

pub fn name(program: Program, cx: &App) -> SharedString {
    match program.title() {
        Some(title) => title.into(),
        None => i18n::text("agents.other", cx),
    }
}

/// The logo of the program; a robot for those nobody knows.
pub fn picture(program: Program, size: Pixels) -> AnyElement {
    let logo = match program {
        Program::Claude => Logo::Claude,
        Program::Cursor => Logo::Cursor,
        Program::Codex => Logo::OpenAi,
        Program::Antigravity => Logo::Antigravity,
        Program::OpenCode => Logo::OpenCode,
        Program::Hermes => Logo::Hermes,
        Program::OpenClaw => Logo::OpenClaw,
        Program::Other => {
            let (icon, tone) = Section::Agents.sign();
            return Tile::new(icon, tone).size(size).into_any_element();
        }
    };
    LogoPicture::new(logo, size).plate().into_any_element()
}

/// How an agent with this `key` comes in.
pub fn way(door: &AgentListOutput, key: &str) -> Way {
    let mut args = vec!["mcp".to_owned()];
    if let Some(folder) = &door.data_dir {
        args.extend(data_dir_arguments(folder.clone()));
    }
    Way {
        address: format!("http://127.0.0.1:{}/mcp", door.port),
        key: key.to_owned(),
        program: door.program.clone(),
        args,
    }
}
