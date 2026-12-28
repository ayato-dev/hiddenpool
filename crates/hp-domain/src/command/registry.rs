//! The command registry: one line per `Request` generates `Command`, `CommandName`, parsing
//! from JSON and the visibility filter.

use std::sync::LazyLock;

use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde_json::Value;

use super::agents::{
    AgentAnswer, AgentCreate, AgentDelete, AgentJournal, AgentJournalClear, AgentList, AgentRenew,
    AgentUpdate,
};
use super::app::{AppAutostartGet, AppAutostartSet, AppQuit};
use super::cookies::{CookieClear, CookieExport, CookieImport, CookieList};
use super::engines::{
    EngineCancel, EngineCheck, EngineInstall, EngineList, EnginePause, EngineRemove,
};
use super::extensions::{
    ExtensionAcceptUpdate, ExtensionAdd, ExtensionCatalogue, ExtensionCatalogueAdd,
    ExtensionCheckUpdates, ExtensionDelete, ExtensionList, ExtensionSetCreate, ExtensionSetDelete,
    ExtensionSetUpdate, ProfileExtensions,
};
use super::fingerprints::{
    DeviceBuild, DeviceModels, FingerprintCheck, FingerprintGet, FingerprintRead,
    FingerprintRegenerate, FingerprintRestore, FingerprintUpdate, PresetApply, PresetCreate,
    PresetDelete, PresetList, PresetRename,
};
use super::pages::{
    DialogRespond, PageClick, PageDrag, PageEvaluate, PageGo, PageHover, PageNavigate,
    PagePressKey, PageScreenshot, PageScroll, PageSelect, PageSnapshot, PageText, PageType,
    PageWaitFor, ProfileHandOver, ProfileTake, ProfileWaitForPerson, TabActivate, TabClose,
    TabList, TabOpen,
};
use super::profiles::{
    GroupCreate, GroupDelete, GroupList, GroupUpdate, ProfileBulkUpdate, ProfileClone,
    ProfileCreate, ProfileDataSize, ProfileGet, ProfileList, ProfilePurge, ProfileRestore,
    ProfileRevert, ProfileTrash, ProfileUpdate, ProfileUpdateBrowser, StageCreate, StageDelete,
    StageList, StageUpdate, TagDelete, TagList, TagRename, TrashEmpty,
};
use super::routes::{
    PlacesBring, RouteCheck, RouteCreate, RouteDelete, RouteDistribute, RouteGet, RouteImport,
    RouteLink, RouteList, RouteUpdate, VaultOpen, VaultReset,
};
use super::seals::{
    PasswordCheck, ProfileCreateSealed, ProfileLock, ProfilePassword, ProfileSeal, ProfileUnlock,
    ProfileUnseal,
};
use super::sessions::{ProfileLaunch, ProfileReroute, ProfileStop, SessionList};
use super::settings::{SettingsGeneralGet, SettingsGeneralSet};
use super::subscriptions::{
    SubscriptionAdd, SubscriptionDelete, SubscriptionList, SubscriptionRefresh,
};
use super::system::{
    OperationCancel, OperationGet, StorageUsage, SystemReport, SystemSnapshot, SystemStatus,
};
use super::transfer::{ProfileExport, ProfileImport, ProfileImportLook};
use super::upkeep::{
    BackupList, BackupMake, BackupRestore, UpdateCancel, UpdateCheck, UpdateInstall, UpdateStatus,
};
use super::{Caller, CommandMeta, Request, fields};
use crate::error::{CommandError, ErrorCode};

macro_rules! commands {
    ($($variant:ident($ty:ty)),+ $(,)?) => {
        /// A parsed command with typed parameters.
        #[derive(Debug, Clone)]
        pub enum Command {
            $($variant($ty)),+
        }

        /// The name of a command without its parameters.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum CommandName {
            $($variant),+
        }

        $(
            impl From<$ty> for Command {
                fn from(request: $ty) -> Self {
                    Self::$variant(request)
                }
            }
        )+

        impl CommandName {
            pub const ALL: &'static [CommandName] = &[$(CommandName::$variant),+];

            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => <$ty as Request>::NAME),+
                }
            }

            #[must_use]
            pub fn meta(self) -> CommandMeta {
                match self {
                    $(Self::$variant => <$ty as Request>::META),+
                }
            }

            /// What its parameters look like and what it is for, in the words of the comments
            /// beside them. Agents read it.
            #[must_use]
            pub fn schema(self) -> &'static Value {
                match self {
                    $(Self::$variant => {
                        static SCHEMA: LazyLock<Value> = LazyLock::new(schema_of::<$ty>);
                        &SCHEMA
                    }),+
                }
            }

            #[must_use]
            pub fn parse(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|n| n.as_str() == name)
            }
        }

        impl Command {
            #[must_use]
            pub fn name(&self) -> CommandName {
                match self {
                    $(Self::$variant(_) => CommandName::$variant),+
                }
            }

            /// The parameters as JSON, the form that goes over the wire and into the audit.
            #[must_use]
            pub fn params(&self) -> Value {
                let value = match self {
                    $(Self::$variant(request) => serde_json::to_value(request)),+
                };
                value.unwrap_or(Value::Null)
            }

            fn from_value(name: CommandName, params: Value) -> Result<Self, serde_json::Error> {
                match name {
                    $(CommandName::$variant => serde_json::from_value(params).map(Self::$variant)),+
                }
            }
        }
    };
}

commands! {
    SystemStatus(SystemStatus),
    SystemSnapshot(SystemSnapshot),
    SystemReport(SystemReport),
    StorageUsage(StorageUsage),
    OperationGet(OperationGet),
    OperationCancel(OperationCancel),
    SettingsGeneralGet(SettingsGeneralGet),
    SettingsGeneralSet(SettingsGeneralSet),
    AppAutostartGet(AppAutostartGet),
    AppAutostartSet(AppAutostartSet),
    AppQuit(AppQuit),
    BackupList(BackupList),
    BackupMake(BackupMake),
    BackupRestore(BackupRestore),
    UpdateStatus(UpdateStatus),
    UpdateCheck(UpdateCheck),
    UpdateInstall(UpdateInstall),
    UpdateCancel(UpdateCancel),
    AgentList(AgentList),
    AgentCreate(AgentCreate),
    AgentUpdate(AgentUpdate),
    AgentRenew(AgentRenew),
    AgentDelete(AgentDelete),
    AgentAnswer(AgentAnswer),
    AgentJournal(AgentJournal),
    AgentJournalClear(AgentJournalClear),
    ProfileList(ProfileList),
    ProfileGet(ProfileGet),
    ProfileCreate(ProfileCreate),
    ProfileUpdate(ProfileUpdate),
    ProfileBulkUpdate(ProfileBulkUpdate),
    ProfileUpdateBrowser(ProfileUpdateBrowser),
    ProfileRevert(ProfileRevert),
    ProfileClone(ProfileClone),
    ProfileTrash(ProfileTrash),
    ProfileRestore(ProfileRestore),
    ProfileDataSize(ProfileDataSize),
    ProfilePurge(ProfilePurge),
    ProfileExport(ProfileExport),
    ProfileImportLook(ProfileImportLook),
    ProfileImport(ProfileImport),
    CookieList(CookieList),
    CookieImport(CookieImport),
    CookieExport(CookieExport),
    CookieClear(CookieClear),
    ExtensionList(ExtensionList),
    ExtensionAdd(ExtensionAdd),
    ExtensionCatalogue(ExtensionCatalogue),
    ExtensionCatalogueAdd(ExtensionCatalogueAdd),
    ExtensionDelete(ExtensionDelete),
    ExtensionCheckUpdates(ExtensionCheckUpdates),
    ExtensionAcceptUpdate(ExtensionAcceptUpdate),
    ExtensionSetCreate(ExtensionSetCreate),
    ExtensionSetUpdate(ExtensionSetUpdate),
    ExtensionSetDelete(ExtensionSetDelete),
    ProfileExtensions(ProfileExtensions),
    ProfileCreateSealed(ProfileCreateSealed),
    PasswordCheck(PasswordCheck),
    ProfileSeal(ProfileSeal),
    ProfileUnlock(ProfileUnlock),
    ProfilePassword(ProfilePassword),
    ProfileUnseal(ProfileUnseal),
    ProfileLock(ProfileLock),
    FingerprintCheck(FingerprintCheck),
    FingerprintGet(FingerprintGet),
    FingerprintRead(FingerprintRead),
    DeviceModels(DeviceModels),
    DeviceBuild(DeviceBuild),
    PresetList(PresetList),
    PresetCreate(PresetCreate),
    PresetRename(PresetRename),
    PresetDelete(PresetDelete),
    PresetApply(PresetApply),
    FingerprintRegenerate(FingerprintRegenerate),
    FingerprintRestore(FingerprintRestore),
    FingerprintUpdate(FingerprintUpdate),
    TrashEmpty(TrashEmpty),
    SessionList(SessionList),
    ProfileLaunch(ProfileLaunch),
    ProfileStop(ProfileStop),
    ProfileReroute(ProfileReroute),
    ProfileHandOver(ProfileHandOver),
    ProfileWaitForPerson(ProfileWaitForPerson),
    ProfileTake(ProfileTake),
    TabList(TabList),
    TabOpen(TabOpen),
    TabActivate(TabActivate),
    TabClose(TabClose),
    PageNavigate(PageNavigate),
    PageGo(PageGo),
    PageSnapshot(PageSnapshot),
    PageText(PageText),
    PageScreenshot(PageScreenshot),
    PageClick(PageClick),
    PageType(PageType),
    PagePressKey(PagePressKey),
    PageSelect(PageSelect),
    PageHover(PageHover),
    PageScroll(PageScroll),
    PageDrag(PageDrag),
    PageWaitFor(PageWaitFor),
    PageEvaluate(PageEvaluate),
    DialogRespond(DialogRespond),
    RouteList(RouteList),
    RouteGet(RouteGet),
    RouteCreate(RouteCreate),
    RouteUpdate(RouteUpdate),
    RouteDelete(RouteDelete),
    RouteImport(RouteImport),
    RouteCheck(RouteCheck),
    PlacesBring(PlacesBring),
    RouteDistribute(RouteDistribute),
    RouteLink(RouteLink),
    SubscriptionList(SubscriptionList),
    SubscriptionAdd(SubscriptionAdd),
    SubscriptionRefresh(SubscriptionRefresh),
    SubscriptionDelete(SubscriptionDelete),
    VaultReset(VaultReset),
    VaultOpen(VaultOpen),
    EngineList(EngineList),
    EngineInstall(EngineInstall),
    EnginePause(EnginePause),
    EngineCancel(EngineCancel),
    EngineCheck(EngineCheck),
    EngineRemove(EngineRemove),
    GroupList(GroupList),
    GroupCreate(GroupCreate),
    GroupUpdate(GroupUpdate),
    GroupDelete(GroupDelete),
    StageList(StageList),
    StageCreate(StageCreate),
    StageUpdate(StageUpdate),
    StageDelete(StageDelete),
    TagList(TagList),
    TagRename(TagRename),
    TagDelete(TagDelete),
}

fn schema_of<T: JsonSchema>() -> Value {
    let settings = SchemaSettings::draft2020_12();
    let settings = settings.with(|settings| settings.inline_subschemas = true);
    settings.into_generator().into_root_schema_for::<T>().into()
}

fn unknown_command(name: &str) -> CommandError {
    CommandError::new(
        ErrorCode::ValidationError,
        [("field", "command"), ("value", name)],
    )
}

fn bad_params(name: &str, detail: &str) -> CommandError {
    CommandError::new(
        ErrorCode::ValidationError,
        [("field", "params"), ("command", name), ("detail", detail)],
    )
}

impl CommandName {
    /// Commands the caller may see and call. `ui_only` commands are hidden from CLI and MCP.
    #[must_use]
    pub fn visible_to(caller: &Caller) -> Vec<CommandName> {
        let all = Self::ALL.iter().copied();
        all.filter(|name| !name.is_hidden_from(caller)).collect()
    }

    fn is_hidden_from(self, caller: &Caller) -> bool {
        self.meta().ui_only && matches!(caller, Caller::Cli | Caller::Mcp { .. })
    }
}

impl Command {
    /// Parses a command for MCP, CLI and the wire. Missing parameters mean an empty object.
    /// A `ui_only` command is answered like an unknown one for CLI and MCP (01 §4.2).
    pub fn from_json(name: &str, params: Value, caller: &Caller) -> Result<Self, CommandError> {
        let command_name = CommandName::parse(name)
            .filter(|name| !name.is_hidden_from(caller))
            .ok_or_else(|| unknown_command(name))?;
        let params = if params.is_null() {
            Value::Object(serde_json::Map::new())
        } else {
            params
        };
        if let Some(field) = fields::unknown(command_name.schema(), &params) {
            return Err(bad_params(name, &format!("unknown field `{field}`")));
        }
        Self::from_value(command_name, params).map_err(|e| bad_params(name, &e.to_string()))
    }

    #[must_use]
    pub fn meta(&self) -> CommandMeta {
        self.name().meta()
    }
}
