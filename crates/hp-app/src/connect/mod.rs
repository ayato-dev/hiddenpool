//! Programs people have agents in. A person presses a button, and the way to HiddenPool stands in
//! the settings of their program: only our own entry is touched, whatever else is there stays as
//! it is, to the letter. The ways of others change: when one does, it is here.

mod json;
mod toml;
mod yaml;

use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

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
    /// `None`: nobody can tell which edition is here.
    OpenCode(Option<Edition>),
    Hermes,
    OpenClaw,
}

/// The versions of `OpenCode` with words of their own. The first one refuses to start with those of
/// the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edition {
    First,
    Second,
}

/// What a person puts somewhere themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    /// The version of the program it is for, when nobody can tell which one is here.
    pub version: Option<&'static str>,
    pub spot: Spot,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spot {
    Terminal,
    File(PathBuf),
    /// Wherever their program wants an address and a header.
    Program,
}

/// The file has comments or mistakes in it: a person has to put our entry there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreadable;

/// Not all the settings of a program have the way in now.
#[derive(Debug, thiserror::Error)]
#[error("{why}")]
pub struct NotConnected {
    pub why: Trouble,
    /// What is left to do where it did not work.
    pub by_hand: Vec<Recipe>,
}

#[derive(Debug, thiserror::Error)]
pub enum Trouble {
    #[error("this program is not on the computer")]
    NotHere,
    #[error("nobody can tell which version of it is on the computer")]
    Unclear,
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
                let edition = self.edition(&at_home(".config/opencode").join(file));
                one(Shape::OpenCode(edition), ".config/opencode", file)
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

    /// The edition of `OpenCode` that reads this file, by the words others have in it already or by
    /// what is installed. `None`: neither tells.
    fn edition(&self, file: &Path) -> Option<Edition> {
        let known = fs::read_to_string(file).unwrap_or_default();
        let known: Value = serde_json::from_str(&known).unwrap_or_default();
        let (first, second) = (&known["mcp"], &known["mcp"]["servers"]);
        let has_others = |servers: &Value| {
            let mut servers = servers.as_object().into_iter().flatten();
            servers.any(|(name, server)| name != ENTRY && server.get("type").is_some())
        };
        if has_others(second) {
            return Some(Edition::Second);
        }
        if has_others(first) || known.get("provider").is_some() {
            return Some(Edition::First);
        }
        let folders = [
            self.roaming.join("npm/node_modules"),
            self.home.join(".bun/install/global/node_modules"),
        ];
        let has = |package: &str| folders.iter().any(|folder| folder.join(package).is_dir());
        match (has("opencode-ai"), has("@opencode/cli")) {
            (true, false) => Some(Edition::First),
            (false, true) => Some(Edition::Second),
            // Our own entry stands where a person has put it.
            _ if second.get(ENTRY).is_some() => Some(Edition::Second),
            _ if first.get(ENTRY).is_some() => Some(Edition::First),
            _ => None,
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

    /// Agents are called after their program, with a number when there are several.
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
        let mut failed = files.is_empty().then(|| NotConnected {
            why: Trouble::NotHere,
            by_hand: self.by_hand(places, way),
        });
        for (shape, file) in files {
            if let Err(why) = change(shape, &file, Some(way)) {
                let by_hand = Vec::new();
                let failed = failed.get_or_insert(NotConnected { why, by_hand });
                failed.by_hand.extend(shape.recipes(&file, way));
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// Takes our entry out of the settings of the program, if its key is the one of the agent that
    /// is `gone`. An agent is known by the last letters of its key. Answers with the files that
    /// have an entry all the same, and with a key of none of those who have `stayed`.
    pub fn disconnect(self, places: &Places, gone: &str, stayed: &[String]) -> Vec<PathBuf> {
        let mut files = places.files(self);
        files.retain(|(shape, file)| {
            let is_out = forget(*shape, file, gone, stayed).unwrap_or_else(|error| {
                tracing::warn!(%error, "an agent that is gone stays in the settings of its program");
                false
            });
            !is_out
        });
        files.into_iter().map(|(_, file)| file).collect()
    }

    /// Our program has moved, and this one still starts it from where it was. Its entry is led to
    /// where it is now: the `way` in with the key the entry has already.
    pub fn lead_again(self, places: &Places, hint: &str, way: impl Fn(&str) -> Way) {
        for (shape, file) in places.files(self) {
            let text = read(&file).unwrap_or_default();
            let ours = shape.ours(&text);
            let Some(key) = keys(&ours).find(|key| key.ends_with(hint)) else {
                continue;
            };
            if shape.program(&text).is_none_or(|program| program.exists()) {
                continue;
            }
            match change(shape, &file, Some(&way(key))) {
                Ok(()) => tracing::info!(program = ?self, "a program finds ours again"),
                Err(error) => tracing::warn!(%error, "a program looks for ours where it was"),
            }
        }
    }

    /// What a person tells the program with their own hands.
    pub fn by_hand(self, places: &Places, way: &Way) -> Vec<Recipe> {
        let mut files = places.files(self);
        if files.is_empty() {
            files.extend(self.usual_file(places));
        }
        let recipes = files
            .iter()
            .flat_map(|(shape, file)| shape.recipes(file, way));
        let mut recipes: Vec<Recipe> = recipes.collect();
        if recipes.is_empty() {
            let Way { address, key, .. } = way;
            recipes.push(Recipe {
                version: None,
                spot: Spot::Program,
                text: format!("{address}\nAuthorization: Bearer {key}"),
            });
        }
        recipes
    }

    /// Where the settings will be when the program is here.
    fn usual_file(self, places: &Places) -> Option<(Shape, PathBuf)> {
        let home = |file: &str| places.home.join(file);
        Some(match self {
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
            Self::OpenCode => {
                let file = home(".config/opencode/opencode.json");
                (Shape::OpenCode(places.edition(&file)), file)
            }
            Self::Hermes => (Shape::Hermes, home(".hermes/config.yaml")),
            Self::OpenClaw => (Shape::OpenClaw, home(".openclaw/openclaw.json")),
            Self::Other => return None,
        })
    }
}

/// See [`Program::disconnect`]. `false`: an entry is there, and nobody comes in with its key.
fn forget(shape: Shape, file: &Path, gone: &str, stayed: &[String]) -> Result<bool, Trouble> {
    let ours = shape.ours(&read(file)?);
    let has = |hint: &str| keys(&ours).any(|key| key.ends_with(hint));
    if has(gone) {
        change(shape, file, None)?;
        return Ok(true);
    }
    Ok(keys(&ours).next().is_none() || stayed.iter().any(|hint| has(hint)))
}

/// Reads the file, changes our entry in it and puts it back whole.
fn change(shape: Shape, file: &Path, way: Option<&Way>) -> Result<(), Trouble> {
    if way.is_some() && shape == Shape::OpenCode(None) {
        return Err(Trouble::Unclear);
    }
    let _lock = (shape == Shape::ClaudeCode).then(|| Lock::take(file));
    let old = read(file)?;
    let new = shape.put(&old, way);
    let new = new.map_err(|Unreadable| Trouble::Unreadable(file.to_owned()))?;
    if new != old {
        replace(file, &new)?;
    }
    Ok(())
}

/// A file that is not there says nothing.
fn read(file: &Path) -> io::Result<String> {
    match fs::read_to_string(file) {
        // Some programs of Windows put an invisible mark at the beginning.
        Ok(text) => Ok(text.trim_start_matches('\u{feff}').to_owned()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error),
    }
}

/// The keys of agents in a text, whatever it is.
fn keys(text: &str) -> impl Iterator<Item = &str> {
    let is_part = |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
    text.match_indices(hp_mcp::KEY_PREFIX)
        .map(move |(start, _)| {
            let key = &text[start..];
            &key[..key.find(|letter| !is_part(letter)).unwrap_or(key.len())]
        })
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

/// How the lines of a text end.
fn line_end(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

impl Edition {
    const ALL: [Self; 2] = [Self::First, Self::Second];

    fn title(self) -> &'static str {
        match self {
            Self::First => "OpenCode 1",
            Self::Second => "OpenCode 2",
        }
    }
}

impl Shape {
    fn entry(self, way: &Way) -> Map<String, Value> {
        let Way {
            address,
            key,
            program,
            args,
        } = way;
        let address = json!(address);
        let headers = json!({ "Authorization": format!("Bearer {key}") });
        let members = match self {
            Self::ClaudeCode => vec![
                ("type", json!("http")),
                ("url", address),
                ("headers", headers),
            ],
            Self::ClaudeDesktop | Self::Codex => vec![
                ("command", json!(program)),
                ("args", json!(args)),
                ("env", json!({ KEY_ENV: key })),
            ],
            Self::Cursor | Self::Hermes => vec![("url", address), ("headers", headers)],
            Self::Antigravity => vec![("serverUrl", address), ("headers", headers)],
            Self::OpenCode(_) => vec![
                ("type", json!("remote")),
                ("url", address),
                ("oauth", json!(false)),
                ("headers", headers),
            ],
            Self::OpenClaw => vec![
                ("url", address),
                ("transport", json!("streamable-http")),
                ("headers", headers),
            ],
        };
        let members = members.into_iter();
        members
            .map(|(name, value)| (name.to_owned(), value))
            .collect()
    }

    /// Where our entry belongs, and after that where it may stand for another edition.
    fn paths(self) -> &'static [&'static [&'static str]] {
        const FIRST: &[&str] = &["mcp", ENTRY];
        const SECOND: &[&str] = &["mcp", "servers", ENTRY];
        match self {
            Self::OpenCode(Some(Edition::First)) => &[FIRST, SECOND],
            Self::OpenCode(_) => &[SECOND, FIRST],
            Self::OpenClaw => &[SECOND],
            Self::Codex | Self::Hermes => &[&["mcp_servers", ENTRY]],
            Self::ClaudeCode | Self::ClaudeDesktop | Self::Cursor | Self::Antigravity => {
                &[&["mcpServers", ENTRY]]
            }
        }
    }

    fn remove(self, text: &str, path: &[&str]) -> Result<String, Unreadable> {
        match self {
            Self::Codex => toml::remove(text, path),
            Self::Hermes => yaml::remove(text, path),
            _ => json::remove(text, path),
        }
    }

    /// What is written at the end of the `path`.
    fn text_at(self, text: &str, path: &[&str]) -> Result<Option<String>, Unreadable> {
        match self {
            Self::Codex => toml::text_at(text, path),
            Self::Hermes => yaml::text_at(text, path),
            _ => json::text_at(text, path),
        }
    }

    /// What the settings say of us: our entry, or everything when nobody can tell where it is.
    fn ours(self, text: &str) -> String {
        let entries = self.paths().iter().map(|path| self.text_at(text, path));
        let entries: Result<Vec<_>, _> = entries.collect();
        match entries {
            Ok(entries) => entries.into_iter().flatten().collect(),
            Err(Unreadable) => text.to_owned(),
        }
    }

    /// The program our entry starts. Most programs go to an address instead.
    fn program(self, text: &str) -> Option<PathBuf> {
        if !matches!(self, Self::ClaudeDesktop | Self::Codex) {
            return None;
        }
        let path = [self.paths().first()?, &["command"][..]].concat();
        let program = self.text_at(text, &path).ok()??;
        Some(program.into())
    }

    /// The text of the settings with our entry, or without it when there is no `way`. What the
    /// person has added to it stays.
    fn put(self, text: &str, way: Option<&Way>) -> Result<String, Unreadable> {
        /// What leads to the other side. With two of them an entry could go the wrong way.
        const LEADS: [&str; 6] = ["type", "url", "serverUrl", "command", "args", "transport"];
        let Some((path, others)) = self.paths().split_first() else {
            return Ok(text.to_owned());
        };
        let mut text = text.to_owned();
        for other in others {
            text = self.remove(&text, other)?;
        }
        let Some(way) = way else {
            return self.remove(&text, path);
        };
        let entry = self.entry(way);
        for lead in LEADS.iter().filter(|lead| !entry.contains_key(**lead)) {
            text = self.remove(&text, &[path, &[*lead][..]].concat())?;
        }
        let ours = path.iter().rev().fold(entry, |inside, name| {
            Map::from_iter([((*name).to_owned(), Value::Object(inside))])
        });
        match self {
            Self::Codex => toml::merge(&text, &ours),
            Self::Hermes => yaml::merge(&text, &ours),
            _ => json::merge(&text, &ours),
        }
    }

    /// What a person does when it is up to them to change this `file`.
    fn recipes(self, file: &Path, way: &Way) -> Vec<Recipe> {
        let recipe = |spot, text| Recipe {
            version: None,
            spot,
            text,
        };
        match self {
            Self::ClaudeCode => {
                let Way { address, key, .. } = way;
                // It does not take a second one with the same name.
                let is_known = match fs::read_to_string(file) {
                    Ok(known) => known.contains(&format!("\"{ENTRY}\"")),
                    Err(error) => error.kind() != ErrorKind::NotFound,
                };
                let remove = if is_known {
                    format!("claude mcp remove --scope user {ENTRY}\n")
                } else {
                    String::new()
                };
                let text = format!(
                    "{remove}claude mcp add --scope user --transport http {ENTRY} {address} \
                     --header \"Authorization: Bearer {key}\""
                );
                vec![recipe(Spot::Terminal, text)]
            }
            Self::OpenCode(None) => {
                let of_edition = |edition: Edition| {
                    let recipes = Self::OpenCode(Some(edition)).recipes(file, way).into_iter();
                    recipes.map(move |recipe| Recipe {
                        version: Some(edition.title()),
                        ..recipe
                    })
                };
                Edition::ALL.into_iter().flat_map(of_edition).collect()
            }
            _ => {
                let alone = self.put("", Some(way)).unwrap_or_default();
                // As this system writes it.
                let file = file.components().collect();
                vec![recipe(Spot::File(file), alone.trim().to_owned())]
            }
        }
    }
}

#[cfg(test)]
mod tests;
