//! Programs that work with the profiles over MCP (06 §4–§6): what each of them may do, what the
//! person is asked about, and what is kept of their work.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::Command;
use crate::error::ErrorCode;
use crate::id::{AgentId, AskId, ProfileId};
use crate::profile::AgentName;

/// How much an agent may do by itself.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AgentLevel {
    /// See everything and change nothing.
    Look,
    /// Work; the person is asked before anything dangerous.
    #[default]
    Work,
    /// Work without questions, but for what cannot be undone.
    All,
}

impl AgentLevel {
    pub const ALL: [Self; 3] = [Self::Look, Self::Work, Self::All];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Look => "look",
            Self::Work => "work",
            Self::All => "all",
        }
    }
}

/// What a command takes from an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    /// Changes nothing.
    Look,
    Work,
    /// The word of the person, once or for always.
    Consent,
    /// The word of the person every time: there is no way back.
    ConsentEachTime,
}

impl Command {
    /// `None`: not for agents at all. They can neither widen their rights nor touch passwords,
    /// settings and the program itself.
    #[must_use]
    pub fn need(&self) -> Option<Need> {
        let needs = self.name().need()?;
        let raised = match self {
            // Sites will see the address of this computer, now or whenever it opens.
            Self::ProfileLaunch(request) => request.allow_direct,
            Self::ProfileUpdate(request) => request.patch.skip_direct_prompt == Some(true),
            _ => false,
        };
        Some(if raised {
            needs.max(Need::Consent)
        } else {
            needs
        })
    }
}

impl crate::command::CommandName {
    /// The least a command of this name takes.
    #[must_use]
    pub fn need(self) -> Option<Need> {
        let meta = self.meta();
        if meta.ui_only {
            return None;
        }
        match self {
            Self::SystemStatus
            | Self::SystemSnapshot
            | Self::SystemReport
            | Self::StorageUsage
            | Self::OperationGet
            | Self::OperationCancel
            | Self::SettingsGeneralGet
            | Self::SettingsGeneralSet
            | Self::AppAutostartGet
            | Self::AppAutostartSet
            | Self::AppQuit
            | Self::BackupList
            | Self::BackupMake
            | Self::UpdateStatus
            | Self::VaultReset => None,
            // Whoever has the cookies is signed in where the profile is.
            Self::ProfilePurge | Self::TrashEmpty | Self::CookieExport => {
                Some(Need::ConsentEachTime)
            }
            // They bring programs of others onto the computer and into the profiles.
            Self::ExtensionAdd
            | Self::ExtensionAcceptUpdate
            | Self::ExtensionDelete
            | Self::EngineInstall => Some(Need::Consent),
            _ if meta.dangerous => Some(Need::Consent),
            _ if meta.read_only => Some(Need::Look),
            _ => Some(Need::Work),
        }
    }
}

/// An agent the person has let in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentCard {
    pub id: AgentId,
    pub name: AgentName,
    pub level: AgentLevel,
    /// The last characters of its key, to tell one from another.
    pub hint: String,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<i64>,
    /// What it need not ask about any more.
    #[serde(default)]
    pub allowed: Vec<Allowed>,
}

/// The person has said yes for always.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Allowed {
    pub command: String,
    /// `None`: with every profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
}

/// An agent waits for the word of the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub id: AskId,
    pub agent_id: AgentId,
    pub agent: AgentName,
    pub command: String,
    pub profile_ids: Vec<ProfileId>,
    /// The site of the page, for what is done to a page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    /// What exactly it wants, as JSON without anything secret.
    pub params: serde_json::Value,
    pub asked_at: i64,
    /// After this nobody waits any more.
    pub until: i64,
    /// Whether the person may say yes for always.
    pub can_remember: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Remember {
    /// Only this time.
    No,
    /// With the profiles it is about now.
    Profiles,
    Everywhere,
}

/// What the person has said about a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Consent {
    Given,
    /// Some time before, for always.
    Remembered,
    Refused,
    /// Nobody has answered in time.
    Unanswered,
}

/// One call of an agent, for the person to look at later. Without what it has typed, without
/// passwords, and with sites instead of addresses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub id: i64,
    pub at: i64,
    /// `None`: it has been removed since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<AgentId>,
    pub agent: String,
    pub command: String,
    pub profile_ids: Vec<ProfileId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    pub params: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consent: Option<Consent>,
    /// `None`: it has worked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorCode>,
    pub took_ms: i64,
}

/// How the door for agents is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Door {
    #[default]
    Closed,
    Open {
        /// `None`: programs that start us themselves can come in, others cannot.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<PortProblem>,
    },
    /// Nobody can come in.
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortProblem {
    /// Another program listens there.
    Taken,
    /// Windows keeps it for itself (Hyper-V, WSL, Docker).
    Reserved,
    Other,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::command::{Caller, CommandName};

    fn need(name: &str, params: serde_json::Value) -> Option<Need> {
        Command::from_json(name, params, &Caller::Ui)
            .unwrap()
            .need()
    }

    #[test]
    fn the_dangerous_waits_for_a_word() {
        let id = ProfileId::new();
        let launch = |direct: bool| json!({ "profile_ids": [id], "allow_direct": direct });
        assert_eq!(need("profile_launch", launch(false)), Some(Need::Work));
        assert_eq!(need("profile_launch", launch(true)), Some(Need::Consent));
        let patch = |patch: serde_json::Value| json!({ "profile_id": id, "patch": patch });
        assert_eq!(
            need("profile_update", patch(json!({ "name": "A" }))),
            Some(Need::Work)
        );
        let quiet = patch(json!({ "skip_direct_prompt": true }));
        assert_eq!(need("profile_update", quiet), Some(Need::Consent));
        assert_eq!(need("trash_empty", json!({})), Some(Need::ConsentEachTime));
        assert_eq!(need("profile_list", json!({})), Some(Need::Look));
        let script = json!({ "profile_id": id, "script": "return 1" });
        assert_eq!(need("page_evaluate", script), Some(Need::Consent));
    }

    /// Whoever adds a command has to think about agents: what they may not have is here by name.
    #[test]
    fn agents_get_neither_passwords_nor_settings() {
        let closed: Vec<_> = CommandName::ALL
            .iter()
            .filter(|name| name.need().is_none())
            .map(|name| name.as_str())
            .collect();
        for part in [
            "settings", "app_", "vault", "seal", "unlock", "password", "agent", "link",
        ] {
            for name in CommandName::ALL {
                let name = name.as_str();
                // Locking gives nothing away.
                if name.contains(part) {
                    assert!(closed.contains(&name), "{name} is open to agents");
                }
            }
        }
    }

    #[test]
    fn whatever_agents_see_is_explained_to_them() {
        for name in CommandName::ALL.iter().filter(|name| name.need().is_some()) {
            let schema = name.schema();
            let words = schema.get("description").and_then(|words| words.as_str());
            assert!(
                words.is_some_and(|words| words.len() > 15),
                "{}",
                name.as_str()
            );
        }
    }
}
