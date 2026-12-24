//! Programs people have agents in. A person presses a button, and the way to HiddenPool stands in
//! the settings of their program: only our own entry is touched, whatever else is there stays as
//! it is, to the letter. The ways of others change: when one does, it is here.

mod json;
mod yaml;

use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, value};

use crate::mcp::KEY_ENV;

/// What we are called in the settings of others.
const ENTRY: &str = "hiddenpool";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    /// Claude Code and the app for the desktop: whichever is there, or both.
    Claude,
    Cursor,
    Codex,
    Antigravity,
    OpenCode,
    Hermes,
    OpenClaw,
    Other,
}

/// How an agent comes in.
#[derive(Debug, Clone)]
pub struct Way {
    pub address: String,
    pub key: String,
    /// For programs that start the other side by themselves.
    pub program: String,
    pub args: Vec<String>,
}

/// Where the programs of this person keep their settings.
#[derive(Debug, Clone)]
pub struct Places {
    home: PathBuf,
    /// `%APPDATA%`, or `~/Library/Application Support`.
    roaming: PathBuf,
    local: PathBuf,
}

/// What is written down in a file, each in the words of its program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    ClaudeCode,
    ClaudeDesktop,
    Cursor,
    Codex,
    Antigravity,
    OpenCode,
    Hermes,
    OpenClaw,
}

/// What a person puts somewhere themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ByHand {
    /// Into a terminal.
    Command(String),
    /// Into this file.
    File(PathBuf, String),
    /// Wherever their program wants an address and a header.
    Words(String),
}

/// The file has comments or mistakes in it: a person has to put our entry there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreadable;

#[derive(Debug, thiserror::Error)]
pub enum NotConnected {
    #[error("this program is not on the computer")]
    NotHere,
    #[error("its settings cannot be read: {}", .0.display())]
    Unreadable(PathBuf),
    #[error("its settings cannot be written: {0}")]
    Disk(#[from] io::Error),
}

impl Places {
    /// `None`: the system does not tell.
    pub fn of_this_person() -> Option<Self> {
        let folders = directories::BaseDirs::new()?;
        Some(Self {
            home: folders.home_dir().to_owned(),
            roaming: folders.config_dir().to_owned(),
            local: folders.data_local_dir().to_owned(),
        })
    }

    /// Somewhere else, where nobody's programs are.
    pub fn inside(folder: &Path) -> Self {
        Self {
            home: folder.to_owned(),
            roaming: folder.join("roaming"),
            local: folder.join("local"),
        }
    }

    /// The settings of the `program` that are to be changed. None: it is not here.
    fn files(&self, program: Program) -> Vec<(Shape, PathBuf)> {
        let at_home = |path: &str| self.home.join(path);
        let is_there = |path: &str| at_home(path).exists();
        let one = |shape, folder: &str, file: &str| {
            let folder = at_home(folder);
            let found = folder.is_dir().then(|| (shape, folder.join(file)));
            found.into_iter().collect()
        };
        match program {
            Program::Claude => {
                let mut files = Vec::new();
                if is_there(".claude.json") || is_there(".claude") {
                    files.push((Shape::ClaudeCode, at_home(".claude.json")));
                }
                let folders = self.claude_desktop().into_iter();
                let file = |folder: PathBuf| folder.join("claude_desktop_config.json");
                files.extend(folders.map(|folder| (Shape::ClaudeDesktop, file(folder))));
                files
            }
            Program::Cursor => one(Shape::Cursor, ".cursor", "mcp.json"),
            Program::Codex => one(Shape::Codex, ".codex", "config.toml"),
            Program::Antigravity => {
                const FILE: &str = "mcp_config.json";
                let own = [".gemini/antigravity", ".gemini/antigravity-ide"];
                if !own.iter().any(|folder| is_there(folder)) && !is_there(".antigravity") {
                    return Vec::new();
                }
                // Newer versions share one file, older ones have their own.
                let mut files = vec![at_home(".gemini/config").join(FILE)];
                for file in own.map(|folder| at_home(folder).join(FILE)) {
                    let is_same = |known: &PathBuf| real(known) == real(&file);
                    if file.exists() && !files.iter().any(is_same) {
                        files.push(file);
                    }
                }
                let files = files.into_iter();
                files.map(|file| (Shape::Antigravity, file)).collect()
            }
            Program::OpenCode => {
                let is_with_comments = is_there(".config/opencode/opencode.jsonc");
                let file = if is_with_comments {
                    "opencode.jsonc"
                } else {
                    "opencode.json"
                };
                one(Shape::OpenCode, ".config/opencode", file)
            }
            Program::Hermes => {
                let folders = [self.local.join("hermes"), at_home(".hermes")];
                let folder = folders.into_iter().find(|folder| folder.is_dir());
                let file = folder.map(|folder| (Shape::Hermes, folder.join("config.yaml")));
                file.into_iter().collect()
            }
            Program::OpenClaw => one(Shape::OpenClaw, ".openclaw", "openclaw.json"),
            Program::Other => Vec::new(),
        }
    }

    /// The app from the store of Microsoft has a folder of its own.
    fn claude_desktop(&self) -> Vec<PathBuf> {
        let packages = fs::read_dir(self.local.join("Packages"));
        let packages = packages.into_iter().flatten().flatten();
        let of_claude = |name: &str| name.starts_with("Claude_");
        let its = packages.filter(|entry| entry.file_name().to_str().is_some_and(of_claude));
        let its = its.map(|entry| entry.path().join("LocalCache/Roaming/Claude"));
        let all = std::iter::once(self.roaming.join("Claude")).chain(its);
        all.filter(|folder| folder.is_dir()).collect()
    }
}

/// The file behind a link.
fn real(file: &Path) -> PathBuf {
    fs::canonicalize(file).unwrap_or_else(|_| file.to_owned())
}

impl Program {
    pub const ALL: [Self; 8] = [
        Self::Claude,
        Self::Cursor,
        Self::Codex,
        Self::Antigravity,
        Self::OpenCode,
        Self::Hermes,
        Self::OpenClaw,
        Self::Other,
    ];

    /// Its own name; `None`: nobody knows it.
    pub fn title(self) -> Option<&'static str> {
        Some(match self {
            Self::Claude => "Claude",
            Self::Cursor => "Cursor",
            Self::Codex => "ChatGPT Codex",
            Self::Antigravity => "Antigravity",
            Self::OpenCode => "OpenCode",
            Self::Hermes => "Hermes",
            Self::OpenClaw => "OpenClaw",
            Self::Other => return None,
        })
    }

    /// Agents are called after their program, unless the person has renamed them.
    pub fn of(name: &str) -> Self {
        // What it was called by older versions.
        if name.starts_with("Codex") {
            return Self::Codex;
        }
        let known = Self::ALL.into_iter();
        let mut known = known.filter(|program| {
            let title = program.title();
            title.is_some_and(|title| name.starts_with(title))
        });
        known.next().unwrap_or(Self::Other)
    }

    pub fn is_here(self, places: &Places) -> bool {
        !places.files(self).is_empty()
    }

    /// Puts the way in into the settings of the program, in the place of an older one.
    pub fn connect(self, places: &Places, way: &Way) -> Result<(), NotConnected> {
        let files = places.files(self);
        if files.is_empty() {
            return Err(NotConnected::NotHere);
        }
        for (shape, file) in files {
            change(shape, &file, Some(way))?;
        }
        Ok(())
    }

    /// Takes our entry out of the settings of the program, if it is the one with this key: its
    /// last letters are the `hint`.
    pub fn disconnect(self, places: &Places, hint: &str) {
        for (shape, file) in places.files(self) {
            let has_key = |text: &str| {
                let mut keys = text.split(hp_mcp::KEY_PREFIX).skip(1);
                keys.any(|rest| {
                    let is_part =
                        |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
                    let end = rest.find(|letter| !is_part(letter)).unwrap_or(rest.len());
                    rest[..end].ends_with(hint)
                })
            };
            if !fs::read_to_string(&file).is_ok_and(|text| has_key(&text)) {
                continue;
            }
            if let Err(error) = change(shape, &file, None) {
                tracing::warn!(%error, "an agent that is gone stays in the settings of its program");
            }
        }
    }

    /// What a person tells the program with their own hands.
    pub fn by_hand(self, places: &Places, way: &Way) -> ByHand {
        let Way { address, key, .. } = way;
        let found = places.files(self);
        if found.iter().any(|(shape, _)| *shape == Shape::ClaudeCode) {
            return ByHand::Command(format!(
                "claude mcp add --scope user --transport http {ENTRY} {address} \
                 --header \"Authorization: Bearer {key}\""
            ));
        }
        let home = |file: &str| places.home.join(file);
        let usual = match self {
            Self::Claude => {
                let folder = places.roaming.join("Claude");
                (
                    Shape::ClaudeDesktop,
                    folder.join("claude_desktop_config.json"),
                )
            }
            Self::Cursor => (Shape::Cursor, home(".cursor/mcp.json")),
            Self::Codex => (Shape::Codex, home(".codex/config.toml")),
            Self::Antigravity => (Shape::Antigravity, home(".gemini/config/mcp_config.json")),
            Self::OpenCode => (Shape::OpenCode, home(".config/opencode/opencode.json")),
            Self::Hermes => (Shape::Hermes, home(".hermes/config.yaml")),
            Self::OpenClaw => (Shape::OpenClaw, home(".openclaw/openclaw.json")),
            Self::Other => {
                return ByHand::Words(format!("{address}\nAuthorization: Bearer {key}"));
            }
        };
        let (shape, file) = found.into_iter().next().unwrap_or(usual);
        // In the words the file speaks already.
        let known = fs::read_to_string(&file).unwrap_or_default();
        // As this system writes it.
        let file = file.components().collect();
        ByHand::File(file, shape.text_alone(&known, way))
    }
}

/// Reads the file, changes our entry in it and puts it back whole.
fn change(shape: Shape, file: &Path, way: Option<&Way>) -> Result<(), NotConnected> {
    let _lock = (shape == Shape::ClaudeCode).then(|| Lock::take(file));
    let old = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.into()),
    };
    // Some programs of Windows put an invisible mark at the beginning.
    let old = old.trim_start_matches('\u{feff}');
    let new = shape.put(old, way);
    let new = new.map_err(|Unreadable| NotConnected::Unreadable(file.to_owned()))?;
    if new != old {
        replace(file, &new)?;
    }
    Ok(())
}

/// Nobody ever sees half of the file, and its rights stay as they were. A link stays a link.
fn replace(file: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let file = real(file);
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(".hiddenpool-new");
    let new = file.with_file_name(name);
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // There is a key in it.
    #[cfg(target_os = "macos")]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(&new).and_then(|mut opened| {
        opened.write_all(text.as_bytes())?;
        opened.sync_all()
    });
    let done = written.and_then(|()| {
        if let Ok(known) = fs::metadata(&file) {
            fs::set_permissions(&new, known.permissions())?;
        }
        fs::rename(&new, &file)
    });
    if done.is_err() {
        let _ = fs::remove_file(&new);
    }
    done
}

/// Claude Code writes its file all the time and keeps others away by a folder beside it.
struct Lock(Option<PathBuf>);

impl Lock {
    fn take(file: &Path) -> Self {
        const TRIES: u32 = 20;
        const PAUSE: Duration = Duration::from_millis(50);

        let mut name = file.file_name().unwrap_or_default().to_owned();
        name.push(".lock");
        let folder = file.with_file_name(name);
        for _ in 0..TRIES {
            if fs::create_dir(&folder).is_ok() {
                return Self(Some(folder));
            }
            std::thread::sleep(PAUSE);
        }
        // Left by one that has fallen over.
        Self(None)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(folder) = self.0.take() {
            let _ = fs::remove_dir(folder);
        }
    }
}

impl Shape {
    fn entry(self, way: &Way) -> Value {
        let Way {
            address,
            key,
            program,
            args,
        } = way;
        let headers = json!({ "Authorization": format!("Bearer {key}") });
        match self {
            Self::ClaudeCode => json!({ "type": "http", "url": address, "headers": headers }),
            Self::ClaudeDesktop | Self::Codex => {
                json!({ "command": program, "args": args, "env": { KEY_ENV: key } })
            }
            Self::Cursor | Self::Hermes => json!({ "url": address, "headers": headers }),
            Self::Antigravity => json!({ "serverUrl": address, "headers": headers }),
            Self::OpenCode => {
                json!({ "type": "remote", "url": address, "oauth": false, "headers": headers })
            }
            Self::OpenClaw => {
                json!({ "url": address, "transport": "streamable-http", "headers": headers })
            }
        }
    }

    /// Where the entries of servers are in a file of JSON.
    fn path(self, known: &str) -> &'static [&'static str] {
        match self {
            Self::OpenCode if is_old_opencode(known) => &["mcp", ENTRY],
            Self::OpenCode | Self::OpenClaw => &["mcp", "servers", ENTRY],
            _ => &["mcpServers", ENTRY],
        }
    }

    /// The text of the settings with our entry, or without it when there is no `way`.
    fn put(self, text: &str, way: Option<&Way>) -> Result<String, Unreadable> {
        let entry = way.map(|way| self.entry(way));
        match self {
            Self::Codex => put_toml(text, way),
            Self::Hermes => yaml::put(text, entry.as_ref()),
            _ => json::put(text, self.path(text), entry.as_ref()),
        }
    }

    /// Settings with nothing but our entry in them.
    fn text_alone(self, known: &str, way: &Way) -> String {
        let alone = match self {
            Self::OpenCode => json::put("", self.path(known), Some(&self.entry(way))),
            _ => self.put("", Some(way)),
        };
        alone.unwrap_or_default().trim().to_owned()
    }
}

/// Its first version has the servers one step higher and refuses to start with what it does not
/// know.
fn is_old_opencode(text: &str) -> bool {
    let Ok(known) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let servers = known["mcp"].as_object().into_iter().flatten();
    let mut servers = servers.filter(|(name, _)| *name != "servers");
    known.get("provider").is_some() || servers.any(|(_, server)| server.get("type").is_some())
}

fn put_toml(text: &str, way: Option<&Way>) -> Result<String, Unreadable> {
    const TABLE: &str = "mcp_servers";
    let mut whole: DocumentMut = text.parse().map_err(|_| Unreadable)?;
    let Some(way) = way else {
        if let Some(servers) = whole.get_mut(TABLE).and_then(Item::as_table_like_mut) {
            servers.remove(ENTRY);
        }
        return Ok(whole.to_string());
    };
    let servers = whole.entry(TABLE).or_insert_with(|| {
        let mut servers = Table::new();
        servers.set_implicit(true);
        Item::Table(servers)
    });
    let servers = servers.as_table_like_mut().ok_or(Unreadable)?;
    let mut entry = Table::new();
    entry["command"] = value(&way.program);
    entry["args"] = value(way.args.iter().collect::<Array>());
    let env: InlineTable = [(KEY_ENV, way.key.as_str())].into_iter().collect();
    entry["env"] = value(env);
    servers.insert(ENTRY, Item::Table(entry));
    Ok(whole.to_string())
}

#[cfg(test)]
mod tests;
