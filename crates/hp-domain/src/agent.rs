//! Programs that work with the profiles over MCP (06 §4–§6): what each of them may do, what the
//! person is asked about, and what is kept of their work.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::{Command, CommandName};
use crate::error::ErrorCode;
use crate::id::{AgentId, AskId, ProfileId, RouteId};
use crate::profile::AgentName;

/// What the person has decided about one kind of things an agent does. The later is the stricter.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    Allow,
    /// The person is asked every time, until they say "for always".
    Ask,
    Deny,
}

impl Rule {
    pub const ALL: [Self; 3] = [Self::Allow, Self::Ask, Self::Deny];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Ask => "ask",
            Self::Deny => "deny",
        }
    }
}

/// One kind of things an agent does, as the person sees them in the list of its rights.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// The lists of profiles, proxies, extensions and browsers, and what is in them.
    See,
    /// Open and close profiles.
    Open,
    /// Create profiles and change them.
    Edit,
    /// Look at pages and read them.
    ReadPages,
    /// Go to pages, press and type there.
    UsePages,
    /// Run scripts of its own on pages.
    Scripts,
    /// Whoever has the cookies is signed in where the profile is.
    Cookies,
    Proxies,
    /// Sites see the address of this computer then.
    Direct,
    /// Extensions and browsers: programs of others on this computer.
    Programs,
    /// Whatever is deleted, and closing what the person works with.
    Delete,
}

impl Area {
    pub const ALL: [Self; 11] = [
        Self::See,
        Self::Open,
        Self::Edit,
        Self::ReadPages,
        Self::UsePages,
        Self::Scripts,
        Self::Cookies,
        Self::Proxies,
        Self::Direct,
        Self::Programs,
        Self::Delete,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::See => "see",
            Self::Open => "open",
            Self::Edit => "edit",
            Self::ReadPages => "read_pages",
            Self::UsePages => "use_pages",
            Self::Scripts => "scripts",
            Self::Cookies => "cookies",
            Self::Proxies => "proxies",
            Self::Direct => "direct",
            Self::Programs => "programs",
            Self::Delete => "delete",
        }
    }
}

/// What an agent may do. About what is not here it asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Rights(BTreeMap<Area, Rule>);

/// Without another word: it works by itself and asks before anything dangerous.
impl Default for Rights {
    fn default() -> Self {
        let asks = [
            Area::Scripts,
            Area::Cookies,
            // Whoever changes a proxy decides who sees the traffic of a profile.
            Area::Proxies,
            Area::Direct,
            Area::Programs,
            Area::Delete,
        ];
        asks.into_iter()
            .fold(Self::all(Rule::Allow), |rights, area| {
                rights.with(area, Rule::Ask)
            })
    }
}

impl Rights {
    /// The same for everything.
    #[must_use]
    pub fn all(rule: Rule) -> Self {
        Self(Area::ALL.into_iter().map(|area| (area, rule)).collect())
    }

    #[must_use]
    pub fn with(mut self, area: Area, rule: Rule) -> Self {
        self.0.insert(area, rule);
        self
    }

    #[must_use]
    pub fn rule(&self, area: Area) -> Rule {
        self.0.get(&area).copied().unwrap_or(Rule::Ask)
    }

    /// The one rule for everything; `None`: they differ.
    #[must_use]
    pub fn only_rule(&self) -> Option<Rule> {
        let first = self.rule(Area::See);
        let is_same = Area::ALL.into_iter().all(|area| self.rule(area) == first);
        is_same.then_some(first)
    }

    #[must_use]
    pub fn count(&self, rule: Rule) -> usize {
        let all = Area::ALL.into_iter();
        all.filter(|area| self.rule(*area) == rule).count()
    }

    /// Whether something is forbidden now that was not.
    #[must_use]
    pub fn takes_away_from(&self, old: &Self) -> bool {
        let is_new = |area| self.rule(area) == Rule::Deny && old.rule(area) != Rule::Deny;
        Area::ALL.into_iter().any(is_new)
    }
}

impl Command {
    /// What it belongs to; the strictest rule of these counts. `None`: not for agents at all.
    /// They can neither widen their rights nor touch passwords, settings and the program itself.
    #[must_use]
    pub fn areas(&self) -> Option<Vec<Area>> {
        let mut areas = vec![self.name().area()?];
        areas.extend(self.is_direct().then_some(Area::Direct));
        Some(areas)
    }

    /// Sites will see the address of this computer, now or whenever the profile opens.
    fn is_direct(&self) -> bool {
        match self {
            Self::ProfileLaunch(request) => request.allow_direct,
            Self::ProfileReroute(request) => request.route_id == RouteId::DIRECT,
            Self::ProfileUpdate(request) => request.patch.skip_direct_prompt == Some(true),
            _ => false,
        }
    }

    /// What the person says yes to: its name, or another one when it leads past the proxy.
    #[must_use]
    pub fn wish(&self) -> String {
        let name = self.name().as_str();
        if self.is_direct() {
            format!("{name}_direct")
        } else {
            name.to_owned()
        }
    }
}

impl CommandName {
    /// What a command of this name belongs to. Whoever adds one has to think about agents here.
    #[must_use]
    pub fn area(self) -> Option<Area> {
        Some(match self {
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
            | Self::VaultReset => return None,
            _ if self.meta().ui_only => return None,
            Self::ProfileLaunch
            | Self::ProfileStop
            | Self::ProfileHandOver
            | Self::ProfileWaitForPerson
            | Self::ProfileLock
            | Self::FingerprintCheck => Area::Open,
            Self::TabList
            | Self::PageSnapshot
            | Self::PageText
            | Self::PageScreenshot
            | Self::PageWaitFor => Area::ReadPages,
            Self::TabOpen
            | Self::TabActivate
            | Self::TabClose
            | Self::PageNavigate
            | Self::PageGo
            | Self::PageClick
            | Self::PageType
            | Self::PagePressKey
            | Self::PageSelect
            | Self::PageHover
            | Self::PageScroll
            | Self::PageDrag
            | Self::DialogRespond => Area::UsePages,
            Self::PageEvaluate => Area::Scripts,
            Self::CookieImport | Self::CookieExport | Self::CookieClear => Area::Cookies,
            Self::ProfileReroute
            | Self::RouteCreate
            | Self::RouteUpdate
            | Self::RouteImport
            | Self::RouteCheck
            | Self::RouteDistribute
            | Self::SubscriptionAdd
            | Self::SubscriptionRefresh => Area::Proxies,
            Self::ExtensionAdd
            | Self::ExtensionCheckUpdates
            | Self::ExtensionAcceptUpdate
            | Self::EngineInstall
            | Self::EnginePause
            | Self::EngineCancel
            | Self::EngineCheck => Area::Programs,
            Self::ProfileTrash
            | Self::ProfilePurge
            | Self::TrashEmpty
            | Self::ExtensionDelete
            | Self::ExtensionSetDelete
            | Self::RouteDelete
            | Self::SubscriptionDelete
            | Self::EngineRemove
            | Self::GroupDelete
            | Self::StageDelete
            | Self::TagDelete
            | Self::PresetDelete => Area::Delete,
            _ if self.meta().read_only => Area::See,
            _ => Area::Edit,
        })
    }

    /// There is no way back, so the word "for always" is not offered.
    #[must_use]
    pub fn is_final(self) -> bool {
        matches!(
            self,
            Self::ProfilePurge | Self::TrashEmpty | Self::CookieExport
        )
    }
}

/// An agent the person has let in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentCard {
    pub id: AgentId,
    pub name: AgentName,
    pub rights: Rights,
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
    use crate::command::Caller;

    fn areas(name: &str, params: serde_json::Value) -> Vec<Area> {
        let command = Command::from_json(name, params, &Caller::Ui).unwrap();
        command.areas().unwrap()
    }

    #[test]
    fn whoever_goes_past_the_proxy_needs_two_rights() {
        let id = ProfileId::new();
        let launch = |direct: bool| json!({ "profile_ids": [id], "allow_direct": direct });
        assert_eq!(areas("profile_launch", launch(false)), [Area::Open]);
        let both = [Area::Open, Area::Direct];
        assert_eq!(areas("profile_launch", launch(true)), both);
        let patch = |patch: serde_json::Value| json!({ "profile_id": id, "patch": patch });
        let named = patch(json!({ "name": "A" }));
        assert_eq!(areas("profile_update", named), [Area::Edit]);
        let quiet = patch(json!({ "skip_direct_prompt": true }));
        assert_eq!(areas("profile_update", quiet), [Area::Edit, Area::Direct]);
        assert_eq!(areas("trash_empty", json!({})), [Area::Delete]);
        assert_eq!(areas("profile_list", json!({})), [Area::See]);
    }

    #[test]
    fn what_cannot_be_undone_is_never_among_what_agents_do_by_themselves() {
        let rights = Rights::default();
        for name in CommandName::ALL {
            let Some(area) = name.area() else { continue };
            if name.is_final() || name.meta().dangerous {
                assert_eq!(rights.rule(area), Rule::Ask, "{}", name.as_str());
            }
        }
        assert_eq!(rights.only_rule(), None);
        assert_eq!(Rights::all(Rule::Deny).only_rule(), Some(Rule::Deny));
        let less = rights.clone().with(Area::Open, Rule::Deny);
        assert!(less.takes_away_from(&rights) && !rights.takes_away_from(&less));
        // What a newer version adds is asked about.
        let old: Rights = serde_json::from_value(json!({ "see": "allow" })).unwrap();
        assert_eq!(old.rule(Area::Delete), Rule::Ask);
    }

    /// Whoever adds a command has to think about agents: what they may not have is here by name.
    #[test]
    fn agents_get_neither_passwords_nor_settings() {
        let closed: Vec<_> = CommandName::ALL
            .iter()
            .filter(|name| name.area().is_none())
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
        for name in CommandName::ALL.iter().filter(|name| name.area().is_some()) {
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
