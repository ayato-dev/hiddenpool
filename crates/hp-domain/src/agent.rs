//! Programs that work with the profiles over MCP (06 §4–§6): what each of them may do, what the
//! person is asked about, and what is kept of their work.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::{Command, CommandName};
use crate::error::ErrorCode;
use crate::id::{AgentId, AskId, ProfileId, RouteId};
use crate::profile::{AgentName, LaunchMode, Startup};
use crate::session::OnMismatch;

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

    /// Of everything it belongs to the strictest rule counts.
    #[must_use]
    pub fn rule_for(&self, wish: &Wish) -> Rule {
        let rules = wish.areas().map(|area| self.rule(area));
        rules.fold(Rule::Allow, Rule::max)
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

/// What an agent wants with a command: that which its name tells, and what it does besides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wish {
    name: CommandName,
    own: Area,
    beyond: Vec<Area>,
}

impl Wish {
    /// For what cannot be told by the command alone.
    pub fn add(&mut self, area: Area) {
        if !self.beyond.contains(&area) {
            self.beyond.push(area);
        }
    }

    /// What it belongs to.
    pub fn areas(&self) -> impl Iterator<Item = Area> {
        std::iter::once(self.own).chain(self.beyond.iter().copied())
    }

    /// Whether a yes to this is one to the `other` too, which may want less.
    #[must_use]
    pub fn covers(&self, other: &Self) -> bool {
        let mut others = other.areas();
        self.name == other.name && others.all(|area| self.areas().any(|own| own == area))
    }
}

/// What the person says yes to: `profile_update_direct_proxies`. A yes to the name alone does not
/// cover what the command does besides.
impl fmt::Display for Wish {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name.as_str())?;
        self.beyond
            .iter()
            .try_for_each(|area| write!(f, "_{}", area.as_str()))
    }
}

impl Command {
    /// `None`: not for agents at all. They can neither widen their rights nor touch passwords,
    /// settings and the program itself.
    #[must_use]
    pub fn wish(&self) -> Option<Wish> {
        if self.lets_agents_in() {
            return None;
        }
        let name = self.name();
        let besides = [
            (self.changes_fingerprints(), Area::Edit),
            (self.is_direct(), Area::Direct),
            (self.gives_proxies(), Area::Proxies),
            (self.names_pages(), Area::UsePages),
        ];
        let beyond = besides.into_iter().filter(|(is_so, _)| *is_so);
        Some(Wish {
            name,
            own: name.area()?,
            beyond: beyond.map(|(_, area)| area).collect(),
        })
    }

    /// To the pages of a profile, whenever a person opens it for themselves.
    fn lets_agents_in(&self) -> bool {
        let mode = match self {
            Self::ProfileCreate(request) => Some(request.launch_mode),
            Self::ProfileUpdate(request) => request.patch.launch_mode,
            _ => None,
        };
        mode == Some(LaunchMode::Managed)
    }

    /// To another place or another computer, for every start after this one too.
    fn changes_fingerprints(&self) -> bool {
        matches!(self, Self::ProfileLaunch(request)
            if [request.on_geo_mismatch, request.on_computer_change].contains(&OnMismatch::Fit))
    }

    /// Sites will see the address of this computer, now or whenever the profile opens. A new
    /// profile has nothing to give away yet.
    fn is_direct(&self) -> bool {
        match self {
            // Of a start without a proxy only the cards of its profiles tell.
            Self::ProfileLaunch(request) => request.allow_bare,
            Self::ProfileReroute(request) => {
                request.route_id == RouteId::DIRECT || request.allow_bare
            }
            Self::ProfileUpdate(request) => {
                let patch = &request.patch;
                patch.skip_direct_prompt == Some(true) || patch.route_id == Some(RouteId::DIRECT)
            }
            Self::ProfileBulkUpdate(request) => request.set_skip_direct_prompt == Some(true),
            Self::RouteDelete(request) => request.reassign_to == Some(RouteId::DIRECT),
            Self::RouteDistribute(request) => request.route_ids.contains(&RouteId::DIRECT),
            _ => false,
        }
    }

    /// Gives profiles a proxy, or another way than the one they have.
    fn gives_proxies(&self) -> bool {
        match self {
            Self::ProfileCreate(request) => {
                let mut routes = request.route_ids.iter();
                routes.any(|route| *route != RouteId::DIRECT)
            }
            Self::ProfileUpdate(request) => request.patch.route_id.is_some(),
            Self::RouteDelete(request) => request.reassign_to.is_some(),
            _ => false,
        }
    }

    /// The profile goes to pages as soon as somebody opens it.
    fn names_pages(&self) -> bool {
        let launch = match self {
            Self::ProfileCreate(request) => Some(&request.launch),
            Self::ProfileUpdate(request) => request.patch.launch.as_ref(),
            _ => None,
        };
        launch.is_some_and(|launch| matches!(launch.startup, Startup::Pages(_)))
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
            | Self::ExtensionCatalogueAdd
            | Self::ExtensionCheckUpdates
            | Self::ExtensionAcceptUpdate
            | Self::EngineInstall
            | Self::EnginePause
            | Self::EngineCancel
            | Self::EngineCheck
            | Self::ProfileUpdateBrowser => Area::Programs,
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

    /// Whether the command does something on a page or tells what is there.
    #[must_use]
    pub fn is_about_a_page(self) -> bool {
        let pages = [Area::ReadPages, Area::UsePages, Area::Scripts];
        self.area().is_some_and(|area| pages.contains(&area))
    }

    /// There is no way back.
    #[must_use]
    pub fn is_final(self) -> bool {
        matches!(
            self,
            Self::ProfilePurge | Self::TrashEmpty | Self::CookieExport
        )
    }

    /// Whether one yes may be for every other time. What an extension asks for differs from version
    /// to version.
    #[must_use]
    pub fn can_be_remembered(self) -> bool {
        !self.is_final() && self != Self::ExtensionAcceptUpdate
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
    /// The person has said no to the same a little while ago. Nobody calls them for it.
    #[serde(default)]
    pub is_again: bool,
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

    fn told(name: &str, params: serde_json::Value) -> (Vec<Area>, String) {
        let command = Command::from_json(name, params, &Caller::Ui).unwrap();
        let wish = command.wish().unwrap();
        (wish.areas().collect(), wish.to_string())
    }

    fn areas(name: &str, params: serde_json::Value) -> Vec<Area> {
        told(name, params).0
    }

    #[test]
    fn whoever_goes_past_the_proxy_needs_two_rights() {
        let id = ProfileId::new();
        // A proxy that is switched off hides nothing either.
        let bare = json!({ "profile_ids": [id], "allow_bare": true });
        assert_eq!(areas("profile_launch", bare), [Area::Open, Area::Direct]);
        let bare = json!({ "profile_ids": [id], "route_id": RouteId::new(), "allow_bare": true });
        assert_eq!(
            areas("profile_reroute", bare),
            [Area::Proxies, Area::Direct]
        );
        let patch = |patch: serde_json::Value| json!({ "profile_id": id, "patch": patch });
        let named = patch(json!({ "name": "A" }));
        assert_eq!(areas("profile_update", named), [Area::Edit]);
        let quiet = patch(json!({ "skip_direct_prompt": true }));
        assert_eq!(areas("profile_update", quiet), [Area::Edit, Area::Direct]);
        let all_quiet = json!({ "profile_ids": [id], "set_skip_direct_prompt": true });
        let both = [Area::Edit, Area::Direct];
        assert_eq!(areas("profile_bulk_update", all_quiet), both);
        // No address of this computer is shown for it.
        let ignores = json!({ "ignores_new_address": true });
        assert_eq!(areas("profile_update", patch(ignores)), [Area::Edit]);
        assert_eq!(areas("trash_empty", json!({})), [Area::Delete]);
        assert_eq!(areas("profile_list", json!({})), [Area::See]);
        // Without the values of cookies nobody is signed in anywhere.
        assert_eq!(
            areas("cookie_list", json!({ "profile_id": id })),
            [Area::See]
        );
    }

    #[test]
    fn whoever_changes_a_fingerprint_with_a_start_needs_the_right_to_edit() {
        let launch = |field: &str, answer: &str| {
            let params = json!({ "profile_ids": [ProfileId::new()], field: answer });
            areas("profile_launch", params)
        };
        for field in ["on_geo_mismatch", "on_computer_change"] {
            assert_eq!(launch(field, "align"), [Area::Open, Area::Edit]);
            assert_eq!(launch(field, "as_is"), [Area::Open]);
        }
    }

    #[test]
    fn whoever_gives_a_profile_another_proxy_needs_the_right_for_it() {
        let (id, route) = (ProfileId::new(), RouteId::new());
        let create = |routes: &[RouteId]| {
            let new = json!({ "name": "A", "engine": "aliasmode", "route_ids": routes });
            told("profile_create", new)
        };
        let plain = (vec![Area::Edit], "profile_create".to_owned());
        assert_eq!(create(&[]), plain);
        assert_eq!(create(&[RouteId::DIRECT]), plain);
        let both = vec![Area::Edit, Area::Proxies];
        let wish = "profile_create_proxies".to_owned();
        assert_eq!(create(&[RouteId::DIRECT, route]), (both.clone(), wish));

        let update = |patch: serde_json::Value| {
            told(
                "profile_update",
                json!({ "profile_id": id, "patch": patch }),
            )
        };
        let wish = "profile_update_proxies".to_owned();
        assert_eq!(update(json!({ "route_id": route })), (both, wish));
        let (areas, wish) = update(json!({ "route_id": route, "skip_direct_prompt": true }));
        assert_eq!(areas, [Area::Edit, Area::Direct, Area::Proxies]);
        assert_eq!(wish, "profile_update_direct_proxies");
        let delete = json!({ "route_ids": [route], "reassign_to": RouteId::new() });
        let (areas, wish) = told("route_delete", delete);
        assert_eq!(areas, [Area::Delete, Area::Proxies]);
        assert_eq!(wish, "route_delete_proxies");
    }

    #[test]
    fn whoever_takes_the_proxy_from_a_profile_needs_the_right_to_go_without() {
        let (id, route, direct) = (ProfileId::new(), RouteId::new(), RouteId::DIRECT);
        let distribute = |routes: [RouteId; 2]| {
            let params = json!({ "profile_ids": [id], "route_ids": routes });
            areas("route_distribute", params)
        };
        assert_eq!(distribute([route, route]), [Area::Proxies]);
        assert_eq!(distribute([route, direct]), [Area::Proxies, Area::Direct]);
        let update = json!({ "profile_id": id, "patch": { "route_id": direct } });
        let all = [Area::Edit, Area::Direct, Area::Proxies];
        assert_eq!(areas("profile_update", update), all);
        let delete = json!({ "route_ids": [route], "reassign_to": direct });
        let all = [Area::Delete, Area::Direct, Area::Proxies];
        assert_eq!(areas("route_delete", delete), all);
    }

    #[test]
    fn whoever_names_the_first_pages_needs_the_right_to_go_to_pages() {
        let pages = json!({ "startup": { "pages": ["https://a.example"] } });
        let create = |launch: &serde_json::Value| {
            let new = json!({ "name": "A", "engine": "aliasmode", "launch": launch });
            told("profile_create", new)
        };
        let both = vec![Area::Edit, Area::UsePages];
        let wish = "profile_create_use_pages".to_owned();
        assert_eq!(create(&pages), (both.clone(), wish));
        assert_eq!(
            create(&json!({ "startup": "restore_last" })).0,
            [Area::Edit]
        );
        let update = json!({ "profile_id": ProfileId::new(), "patch": { "launch": pages } });
        assert_eq!(areas("profile_update", update), both);
    }

    #[test]
    fn only_the_person_lets_agents_into_a_profile() {
        let wish = |name, params| {
            let command = Command::from_json(name, params, &Caller::Ui).unwrap();
            command.wish().map(|wish| wish.to_string())
        };
        let id = ProfileId::new();
        for (mode, is_theirs) in [("managed", false), ("normal", true)] {
            let update = json!({ "profile_id": id, "patch": { "launch_mode": mode } });
            assert_eq!(
                wish("profile_update", update).is_some(),
                is_theirs,
                "{mode}"
            );
            let new = json!({ "name": "A", "engine": "aliasmode", "launch_mode": mode });
            assert_eq!(wish("profile_create", new).is_some(), is_theirs, "{mode}");
        }
    }

    #[test]
    fn a_wish_grows_by_what_is_found_out_later() {
        let stop = json!({ "profile_ids": [ProfileId::new()] });
        let stop = Command::from_json("profile_stop", stop, &Caller::Ui).unwrap();
        let mut wish = stop.wish().unwrap();
        let before = wish.clone();
        for _ in 0..2 {
            wish.add(Area::Delete);
        }
        assert!(wish.covers(&before) && !before.covers(&wish));
        assert_eq!(wish.areas().collect::<Vec<_>>(), [Area::Open, Area::Delete]);
        assert_eq!(wish.to_string(), "profile_stop_delete");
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

    /// The command line asks for its `--yes` by this, and programs of agents ask the person.
    #[test]
    fn whatever_deletes_is_known_to_be_dangerous() {
        for name in CommandName::ALL {
            if name.area() == Some(Area::Delete) {
                assert!(name.meta().dangerous, "{}", name.as_str());
            }
        }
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
