//! Letting agents in and looking after them (06 §4–§6). Only the window has these commands: an
//! agent cannot give itself a key or an answer.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Ack, CommandMeta, Request};
use crate::agent::{AgentCard, AgentLevel, Allowed, Ask, Door, JournalEntry, Remember};
use crate::id::{AgentId, AskId};
use crate::profile::AgentName;

const READ: CommandMeta = CommandMeta {
    ui_only: true,
    ..CommandMeta::immediate(true)
};
const WRITE: CommandMeta = CommandMeta {
    ui_only: true,
    ..CommandMeta::immediate(false)
};

macro_rules! request {
    ($ty:ty, $name:literal, $meta:expr, $output:ty) => {
        impl Request for $ty {
            const NAME: &'static str = $name;
            const META: CommandMeta = $meta;
            type Output = $output;
        }
    };
}

/// The door, whoever may come in, and what they wait for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentList {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentListOutput {
    pub door: Door,
    /// Where programs with an address of ours come in.
    pub port: u16,
    /// The program that others start to come in without an address.
    pub program: String,
    /// The folder with the data, when it is not the usual one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<String>,
    pub agents: Vec<AgentCard>,
    /// The oldest first.
    pub asks: Vec<Ask>,
}

request!(AgentList, "agent_list", READ, AgentListOutput);

/// Lets an agent in. Its key is shown only once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentCreate {
    pub name: AgentName,
    #[serde(default)]
    pub level: AgentLevel,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewKey {
    pub agent: AgentCard,
    pub key: String,
}

/// Keys do not go to the log.
impl std::fmt::Debug for NewKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let agent = &self.agent;
        f.debug_struct("NewKey")
            .field("agent", agent)
            .finish_non_exhaustive()
    }
}

request!(AgentCreate, "agent_create", WRITE, NewKey);

/// What to change; a missing field stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentUpdate {
    pub agent_id: AgentId,
    #[serde(default)]
    pub name: Option<AgentName>,
    #[serde(default)]
    pub level: Option<AgentLevel>,
    /// Ask about this again.
    #[serde(default)]
    pub forget: Option<Allowed>,
}

request!(AgentUpdate, "agent_update", WRITE, AgentCard);

/// Another key. The old one opens nothing any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentRenew {
    pub agent_id: AgentId,
}

request!(AgentRenew, "agent_renew", WRITE, NewKey);

/// Shows an agent out at once. What it has done stays in the journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentDelete {
    pub agent_id: AgentId,
}

request!(AgentDelete, "agent_delete", WRITE, Ack);

/// The word of the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentAnswer {
    pub ask_id: AskId,
    pub is_allowed: bool,
    pub remember: Remember,
}

request!(AgentAnswer, "agent_answer", WRITE, Ack);

/// What agents have done, the latest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentJournal {
    /// Only one of them.
    #[serde(default)]
    pub agent_id: Option<AgentId>,
    /// Older than this entry.
    #[serde(default)]
    pub before: Option<i64>,
    pub limit: u32,
}

request!(AgentJournal, "agent_journal", READ, Vec<JournalEntry>);

/// Forgets what agents have done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentJournalClear {}

request!(AgentJournalClear, "agent_journal_clear", WRITE, Ack);
