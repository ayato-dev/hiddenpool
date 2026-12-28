//! Sets the interface up for pictures: opens a hidden window of a given size and shows one
//! scene after another.

use std::path::Path;

use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Keystroke, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, PlatformInput, Point, Render, Task, Window, WindowOptions, point, px,
    size,
};
use hp_domain::command::routes::RouteDistribute;
use hp_domain::command::transfer::{FileContents, FilePart, FileProfile};
use hp_domain::engine::EngineState;
use hp_domain::identity::{ComputerChange, DeviceKind, ScreenSize};
use hp_domain::memory::InMemory;
use hp_domain::profile::{EngineId, ProfileCard, ProfileKind};
use hp_domain::route::{NetProblem, Place};
use hp_domain::session::{CutReason, LaunchProblem};
use hp_domain::settings::{Language, Theme};
use hp_domain::update::{Release, UpdateState};
use hp_domain::{ProfileId, RouteId};

use super::extensions::ExtensionsScreen;
use super::profiles::ProfilesScreen;
use super::profiles::broken::{Broken, Moment, SIZE};
use super::proxies::ProxiesScreen;
use super::section::Section;
use super::settings_screen::{Part, show_part};
use super::shell::Shell;
use super::{
    StartupNotes, Ui, UiError, close_question, i18n, in_memory, palette, shortcuts, transfer,
    window,
};

/// Something worth a picture.
#[derive(Debug, Clone, Copy)]
pub enum Scene {
    Profiles,
    ProfilesChosen,
    ProfilesPointed,
    MenuPointed,
    ProfileMenu,
    ProfilesNotFound,
    ProfilesEmpty,
    ProxiesEmpty,
    ExtensionsEmpty,
    ProfileDetails,
    Fingerprint,
    FingerprintPhone,
    FingerprintMac,
    FingerprintPaste,
    FingerprintChecked,
    ProfilesOpen,
    ProfilesBroken,
    ProfileMoved,
    ProxyNow,
    ProfilesDense,
    ProfileCreate,
    ProfileCreateMac,
    ProfileCreateModels,
    ProfileCreateBuild,
    ProfileCreateDisposable,
    DriverQuestion,
    DriverUpdate,
    DriverRestart,
    Presets,
    PresetSave,
    ProfilePicture,
    Groups,
    Proxies,
    ProxiesChosen,
    ProxyDetails,
    ProxyChain,
    ProxyAdd,
    ProxyFields,
    ProxyFilled,
    ProxyRefused,
    ProxyAddOver,
    VpnFields,
    VpnServer,
    TorAdd,
    ProxyPick,
    Servers,
    ServerDetails,
    TorDetails,
    Subscriptions,
    SubscriptionAdd,
    BrowserQuestion,
    DirectQuestion,
    PlaceQuestion,
    ComputerQuestion,
    ProxyQuestion,
    BareQuestion,
    ForeignQuestion,
    ProfilesLocked,
    ProfileLocked,
    PasswordUnlock,
    PasswordGive,
    PasswordChange,
    PurgeQuestion,
    Extensions,
    ExtensionDetails,
    ExtensionWaits,
    ExtensionAdd,
    ExtensionsReady,
    ExtensionReady,
    ExtensionSets,
    ExtensionTicks,
    ExtensionGive,
    Engines,
    EnginesAtWork,
    EnginesOlder,
    BrowserUpdate,
    BrowserUpdateMissing,
    AgentsEmpty,
    Agents,
    AgentAdd,
    AgentDetails,
    AgentConnect,
    AgentAsks,
    AgentAsksMore,
    AgentsJournal,
    ProfilesHeld,
    ExportQuestion,
    ImportList,
    ImportProxy,
    ImportLocked,
    FileAtWork,
    CookiesLoad,
    UpdateThere,
    CopiesList,
    Settings(Part),
    Palette,
    Shortcuts,
    CloseQuestion,
    #[cfg(target_os = "macos")]
    RemovalQuestion,
    Problems,
}

impl Scene {
    pub fn all() -> impl Iterator<Item = Self> {
        let settings = Part::ALL.into_iter().map(Self::Settings);
        [
            Self::Profiles,
            Self::ProfilesChosen,
            Self::ProfilesPointed,
            Self::MenuPointed,
            Self::ProfileMenu,
            Self::ProfilesNotFound,
            Self::ProfilesEmpty,
            Self::ProxiesEmpty,
            Self::ExtensionsEmpty,
            Self::ProfileDetails,
            Self::Fingerprint,
            Self::FingerprintPhone,
            Self::FingerprintMac,
            Self::FingerprintPaste,
            Self::FingerprintChecked,
            Self::ProfilesOpen,
            Self::ProfilesBroken,
            Self::ProfileMoved,
            Self::ProxyNow,
            Self::ProfilesDense,
            Self::ProfileCreate,
            Self::ProfileCreateMac,
            Self::ProfileCreateModels,
            Self::ProfileCreateBuild,
            Self::ProfileCreateDisposable,
            Self::DriverQuestion,
            Self::DriverUpdate,
            Self::DriverRestart,
            Self::Presets,
            Self::PresetSave,
            Self::ProfilePicture,
            Self::Groups,
            Self::Proxies,
            Self::ProxiesChosen,
            Self::ProxyDetails,
            Self::ProxyChain,
            Self::ProxyAdd,
            Self::ProxyFields,
            Self::ProxyFilled,
            Self::ProxyRefused,
            Self::ProxyAddOver,
            Self::VpnFields,
            Self::VpnServer,
            Self::TorAdd,
            Self::ProxyPick,
            Self::Servers,
            Self::ServerDetails,
            Self::TorDetails,
            Self::Subscriptions,
            Self::SubscriptionAdd,
            Self::BrowserQuestion,
            Self::DirectQuestion,
            Self::PlaceQuestion,
            Self::ComputerQuestion,
            Self::ProxyQuestion,
            Self::BareQuestion,
            Self::ForeignQuestion,
            Self::ProfilesLocked,
            Self::ProfileLocked,
            Self::PasswordUnlock,
            Self::PasswordGive,
            Self::PasswordChange,
            Self::PurgeQuestion,
            Self::Extensions,
            Self::ExtensionDetails,
            Self::ExtensionWaits,
            Self::ExtensionAdd,
            Self::ExtensionsReady,
            Self::ExtensionReady,
            Self::ExtensionSets,
            Self::ExtensionTicks,
            Self::ExtensionGive,
            Self::Engines,
            Self::EnginesAtWork,
            Self::EnginesOlder,
            Self::BrowserUpdate,
            Self::BrowserUpdateMissing,
            Self::AgentsEmpty,
            Self::Agents,
            Self::AgentAdd,
            Self::AgentDetails,
            Self::AgentConnect,
            Self::AgentAsks,
            Self::AgentAsksMore,
            Self::AgentsJournal,
            Self::ProfilesHeld,
            Self::ExportQuestion,
            Self::ImportList,
            Self::ImportProxy,
            Self::ImportLocked,
            Self::FileAtWork,
            Self::CookiesLoad,
            Self::UpdateThere,
            Self::CopiesList,
            Self::Palette,
            Self::Shortcuts,
            Self::CloseQuestion,
            #[cfg(target_os = "macos")]
            Self::RemovalQuestion,
            Self::Problems,
        ]
        .into_iter()
        .chain(settings)
    }

    pub fn name(self) -> String {
        match self {
            Self::Settings(part) => format!("settings-{part:?}").to_lowercase(),
            other => format!("{other:?}").to_lowercase(),
        }
    }
}

pub fn open_window(cx: &mut App) -> Task<Result<(), UiError>> {
    window::open_at(None, cx)
}

/// Windows ignores the size a window is born with until it is shown, and ours never is.
pub fn resize(width: f32, height: f32, cx: &mut App) {
    window::with_window(cx, |window, _| window.resize(size(px(width), px(height))));
}

pub fn choose(theme: Theme, language: Language, cx: &mut App) {
    Ui::global(cx).settings.clone().update(cx, |settings, cx| {
        settings.set_theme(theme, cx);
        settings.set_language(language, cx);
    });
}

pub fn show(scene: Scene, cx: &mut App) {
    let section = match scene {
        Scene::Settings(part) => {
            show_part(part, cx);
            Section::Settings
        }
        Scene::AgentsEmpty
        | Scene::Agents
        | Scene::AgentAdd
        | Scene::AgentDetails
        | Scene::AgentConnect
        | Scene::AgentsJournal => Section::Agents,
        Scene::Engines | Scene::EnginesAtWork | Scene::EnginesOlder => Section::Engines,
        Scene::Extensions
        | Scene::ExtensionsEmpty
        | Scene::ExtensionDetails
        | Scene::ExtensionWaits
        | Scene::ExtensionAdd
        | Scene::ExtensionsReady
        | Scene::ExtensionReady
        | Scene::ExtensionSets
        | Scene::ExtensionGive => Section::Extensions,
        Scene::Proxies
        | Scene::ProxiesEmpty
        | Scene::ProxiesChosen
        | Scene::ProxyDetails
        | Scene::ProxyChain
        | Scene::ProxyAdd
        | Scene::ProxyFields
        | Scene::ProxyFilled
        | Scene::ProxyRefused
        | Scene::VpnFields
        | Scene::VpnServer
        | Scene::TorAdd
        | Scene::Servers
        | Scene::ServerDetails
        | Scene::TorDetails
        | Scene::Subscriptions
        | Scene::SubscriptionAdd => Section::Routes,
        _ => Section::Profiles,
    };
    Ui::global(cx).section.clone().update(cx, |open, cx| {
        *open = section;
        cx.notify();
    });
    if matches!(scene, Scene::Problems) {
        set_notes(
            StartupNotes {
                damaged_settings: Some(if cfg!(windows) {
                    r"C:\Data\settings.toml.damaged-20261222".into()
                } else {
                    "/Volumes/Data/settings.toml.damaged-20261222".into()
                }),
                settings_out_of_reach: false,
                copy_stayed: false,
                log_failed: true,
                crashed_last_time: false,
            },
            cx,
        );
        window::tell_error(&i18n::text("notice.crashed", cx), cx);
    }
    let proxies = Ui::global(cx).proxies.clone();
    let has_servers = matches!(
        scene,
        Scene::Servers | Scene::ServerDetails | Scene::TorDetails | Scene::Subscriptions
    );
    proxies.update(cx, |proxies, cx| {
        proxies.pretend(cx);
        if has_servers {
            proxies.pretend_servers(cx);
        }
    });
    let extensions = Ui::global(cx).extensions.clone();
    if !matches!(scene, Scene::ExtensionsEmpty) {
        extensions.update(cx, super::extensions::ExtensionsStore::pretend);
    }
    if matches!(scene, Scene::ProfilesEmpty) {
        let profiles = Ui::global(cx).profiles.clone();
        profiles.update(cx, super::profiles::ProfilesStore::pretend_nothing);
    }
    if matches!(scene, Scene::ProxiesEmpty) {
        proxies.update(cx, super::proxies::ProxiesStore::pretend_nothing);
    }
    if !matches!(scene, Scene::AgentsEmpty) {
        let has_question = matches!(scene, Scene::AgentAsks | Scene::AgentAsksMore);
        let agents = Ui::global(cx).agents.clone();
        agents.update(cx, |agents, cx| agents.pretend(has_question, cx));
    }
    // The page takes in what has been pretended first.
    cx.defer(move |cx| {
        window::with_window(cx, |window, cx| act(scene, window, cx));
    });
}

/// What a person would do to get there.
fn act(scene: Scene, window: &mut Window, cx: &mut App) {
    match scene {
        Scene::EnginesAtWork => super::engines::pretend(cx),
        Scene::EnginesOlder | Scene::BrowserUpdate | Scene::BrowserUpdateMissing => {
            older_browsers(scene, window, cx);
        }
        Scene::Profiles
        | Scene::ProfilesEmpty
        | Scene::ProxiesEmpty
        | Scene::ExtensionsEmpty
        | Scene::Proxies
        | Scene::Servers
        | Scene::Engines
        | Scene::Extensions
        | Scene::AgentsEmpty
        | Scene::Agents
        | Scene::AgentAsks
        | Scene::Settings(_)
        | Scene::Problems => {}
        Scene::ProxyChain | Scene::TorDetails | Scene::ExtensionDetails => {
            press(&["end", "enter"], window, cx);
        }
        Scene::ProxyFields
        | Scene::ProxyFilled
        | Scene::ProxyRefused
        | Scene::ProxyAddOver
        | Scene::VpnFields
        | Scene::VpnServer
        | Scene::TorAdd
        | Scene::ProxyAdd => add_proxy(scene, window, cx),
        Scene::AgentAdd | Scene::AgentConnect | Scene::AgentsJournal => {
            agents(scene, window, cx);
        }
        Scene::AgentAsksMore => {
            let asks = &Ui::global(cx).agents.read(cx).list().asks;
            if let Some(ask) = asks.first().cloned() {
                super::agents::asks::show(ask, window, cx);
            }
        }
        Scene::ProfilesHeld => {
            let profiles = Ui::global(cx).profiles.clone();
            profiles.update(cx, super::profiles::ProfilesStore::pretend_agents);
            press(&["home", "enter"], window, cx);
        }
        Scene::ExtensionWaits
        | Scene::ExtensionAdd
        | Scene::ExtensionsReady
        | Scene::ExtensionReady
        | Scene::ExtensionSets
        | Scene::ExtensionTicks
        | Scene::ExtensionGive => extensions(scene, window, cx),
        Scene::ServerDetails | Scene::AgentDetails => press(&["home", "enter"], window, cx),
        Scene::Subscriptions => {
            on_proxies(window, cx, |screen, _, cx| screen.show_subscriptions(cx));
        }
        Scene::SubscriptionAdd => on_proxies(window, cx, |screen, window, cx| {
            screen.pretend_paste("https://sub.example.net/s/4f1c", window, cx);
        }),
        Scene::ProxyPick => super::proxies::pick::open(None, |_, _, _| {}, window, cx),
        Scene::BrowserQuestion => super::profiles::gate::open_for_pictures(cx),
        Scene::DirectQuestion | Scene::PlaceQuestion => {
            let profiles = Ui::global(cx).profiles.clone();
            profiles.update(cx, super::profiles::ProfilesStore::pretend_sessions);
            super::profiles::gate::ask_for_pictures(
                matches!(scene, Scene::PlaceQuestion),
                window,
                cx,
            );
        }
        Scene::ProfilesChosen | Scene::ProxiesChosen => {
            press(&["home", "space", "down", "down", "space"], window, cx);
        }
        Scene::ProfileDetails | Scene::ProxyDetails => {
            press(&["home", "down", "enter"], window, cx);
        }
        Scene::Fingerprint => show_fingerprint(DeviceKind::This, window, cx),
        Scene::FingerprintPhone => show_fingerprint(DeviceKind::Android, window, cx),
        Scene::FingerprintMac => show_fingerprint(DeviceKind::Mac, window, cx),
        Scene::FingerprintChecked => show_fingerprint(DeviceKind::Windows, window, cx),
        Scene::FingerprintPaste => super::profiles::pretend_paste(window, cx),
        Scene::ComputerQuestion
        | Scene::ProxyQuestion
        | Scene::BareQuestion
        | Scene::ForeignQuestion => ask_about(problem_in(scene), window, cx),
        Scene::ProfilesLocked
        | Scene::ProfileLocked
        | Scene::PasswordUnlock
        | Scene::PasswordGive
        | Scene::PasswordChange => {
            let profiles = Ui::global(cx).profiles.clone();
            profiles.update(cx, super::profiles::ProfilesStore::pretend_seals);
            passwords(scene, window, cx);
        }
        Scene::ProfilesOpen => {
            let coming = EngineState::Downloading { done: 97_000_000 };
            for engine in [EngineId::ALIASMODE, EngineId::CAMOUCAT] {
                super::engines::pretend_state(&engine, coming, cx);
            }
            let profiles = Ui::global(cx).profiles.clone();
            profiles.update(cx, super::profiles::ProfilesStore::pretend_sessions);
            press(&["home", "down", "enter"], window, cx);
        }
        Scene::ProfilesBroken | Scene::ProfileMoved | Scene::ProxyNow => {
            break_a_proxy(scene, window, cx);
        }
        Scene::ProfilesDense => {
            let profiles = Ui::global(cx).profiles.clone();
            profiles.update(cx, super::profiles::ProfilesStore::pretend_sessions);
            set_dense(true, cx);
        }
        Scene::ExportQuestion
        | Scene::ImportList
        | Scene::ImportProxy
        | Scene::ImportLocked
        | Scene::FileAtWork
        | Scene::CookiesLoad => files(scene, window, cx),
        Scene::UpdateThere => offer_update(cx),
        Scene::CopiesList => super::copies::pretend(window, cx),
        Scene::ProfilesPointed => {
            let right = window.viewport_size().width - px(90.);
            point_at(point(right, px(365.)), window, cx);
        }
        Scene::MenuPointed => point_at(point(px(110.), px(215.)), window, cx),
        Scene::ProfileMenu => right_click(point(px(560.), px(330.)), window, cx),
        Scene::ProfilesNotFound => super::profiles::show_with("name", "no such", cx),
        Scene::ProfileCreate => press(&["secondary-n"], window, cx),
        Scene::ProfileCreateMac
        | Scene::ProfileCreateModels
        | Scene::ProfileCreateBuild
        | Scene::ProfileCreateDisposable
        | Scene::Presets
        | Scene::PresetSave => devices(scene, window, cx),
        Scene::DriverQuestion => ask_about_driver(InMemory::NeedsDriver, window, cx),
        Scene::DriverUpdate => ask_about_driver(InMemory::OldDriver, window, cx),
        Scene::DriverRestart => ask_about_driver(InMemory::NeedsRestart, window, cx),
        Scene::ProfilePicture => super::profiles::pretend_picture(window, cx),
        Scene::Groups => super::profiles::edit_groups(window, cx),
        Scene::PurgeQuestion => super::profiles::ask_to_purge(vec![ProfileId::new()], window, cx),
        Scene::Palette => palette::show(window, cx),
        Scene::Shortcuts => shortcuts::show(window, cx),
        Scene::CloseQuestion => close_question::ask(window, cx),
        #[cfg(target_os = "macos")]
        Scene::RemovalQuestion => super::removal::ask(window, cx),
    }
}

/// There is a newer version of every browser.
fn older_browsers(scene: Scene, window: &mut Window, cx: &mut App) {
    let state = match scene {
        Scene::BrowserUpdateMissing => EngineState::Available,
        _ => EngineState::Installed,
    };
    super::engines::pretend_older(state, cx);
    if matches!(scene, Scene::EnginesOlder) {
        return;
    }
    let profiles = Ui::global(cx).profiles.clone();
    profiles.update(cx, super::profiles::ProfilesStore::pretend_seals);
    profiles.update(cx, super::profiles::ProfilesStore::pretend_sessions);
    let cards = profiles.read(cx).lists().profiles.iter();
    let ids: Vec<ProfileId> = cards.map(|card| card.id).collect();
    super::engines::update(&ids, window, cx);
}

fn offer_update(cx: &mut App) {
    let release = Release {
        version: "0.2.0".to_owned(),
        notes: "https://example.test".to_owned(),
        size: 1,
    };
    let updates = Ui::global(cx).updates.clone();
    updates.update(cx, |updates, cx| {
        updates.pretend(UpdateState::Available { release }, cx);
    });
}

fn on_proxies(
    window: &mut Window,
    cx: &mut App,
    act: impl FnOnce(&mut ProxiesScreen, &mut Window, &mut Context<ProxiesScreen>),
) {
    let shell = Root::read(window, cx).view().clone().downcast::<Shell>();
    if let Ok(shell) = shell {
        let screen = shell.read(cx).proxies().clone();
        screen.update(cx, |screen, cx| act(screen, window, cx));
    }
}

/// The window for new proxies, filled in one way or another.
fn add_proxy(scene: Scene, window: &mut Window, cx: &mut App) {
    if matches!(scene, Scene::ProxyAddOver) {
        press(&["secondary-n"], window, cx);
        super::proxies::pretend_add_over(window, cx);
        return;
    }
    on_proxies(window, cx, |screen, window, cx| {
        let add = screen.pretend_add(window, cx);
        add.update(cx, |add, cx| match scene {
            Scene::ProxyFilled => {
                add.pretend_line("proxy.example.com:1080:alice:s3cret", window, cx);
            }
            Scene::ProxyRefused => add.pretend_line("proxy", window, cx),
            Scene::VpnFields => add.pretend_kind("AmneziaWG", window, cx),
            Scene::VpnServer => add.pretend_kind("VLESS", window, cx),
            Scene::TorAdd => add.pretend_kind("Tor", window, cx),
            Scene::ProxyAdd => {
                let pasted = "198.51.100.40:1080:alice:s3cret\n203.0.113.9:80:192.0.2.7:90\n\
                    socks5://alice:s3cret@198.51.100.41:1080\nне прокси\n198.51.100.42:99999\n";
                add.take_text(pasted, window, cx);
            }
            _ => add.pretend_kind("SOCKS5", window, cx),
        });
    });
}

/// The profile promises more than this computer has.
fn smaller_computer() -> LaunchProblem {
    let size = |width, height| ScreenSize { width, height };
    let changes = vec![
        ComputerChange::Cores { own: 24, real: 8 },
        ComputerChange::Screen {
            own: size(2560, 1440),
            real: size(1920, 1080),
        },
    ];
    LaunchProblem::Computer { changes }
}

/// Where a proxy comes out.
fn warsaw() -> Place {
    Place {
        country: "PL".to_owned(),
        city: Some("Warsaw".to_owned()),
        time_zone: Some("Europe/Warsaw".to_owned()),
        point: None,
        network: Some("Example Net".to_owned()),
    }
}

/// Devices to choose from, one put together by hand, and those put aside.
fn devices(scene: Scene, window: &mut Window, cx: &mut App) {
    let profiles = Ui::global(cx).profiles.clone();
    profiles.update(cx, super::profiles::ProfilesStore::pretend_presets);
    match scene {
        Scene::Presets => super::profiles::edit_presets(window, cx),
        Scene::PresetSave => super::profiles::pretend_preset(window, cx),
        _ => on_profiles(window, cx, |screen, window, cx| {
            let create = screen.pretend_create(window, cx);
            create.update(cx, |create, cx| match scene {
                Scene::ProfileCreateModels => {
                    create.pretend_device(DeviceKind::Windows, cx);
                    create.choose_model(window, cx);
                }
                Scene::ProfileCreateBuild => {
                    create.pretend_device(DeviceKind::Windows, cx);
                    create.open_build(cx);
                }
                Scene::ProfileCreateDisposable => {
                    pretend_memory(InMemory::NeedsDriver, cx);
                    create.pretend_kind(ProfileKind::Disposable, cx);
                }
                _ => create.pretend_device(DeviceKind::Mac, cx),
            });
        }),
    }
}

fn pretend_memory(status: InMemory, cx: &mut App) {
    in_memory::pretend(status, cx);
    in_memory::look_again(cx, |_| {});
}

fn ask_about_driver(status: InMemory, window: &mut Window, cx: &mut App) {
    pretend_memory(status, cx);
    in_memory::offer(|_, _| {}, window, cx);
}

fn show_fingerprint(device: DeviceKind, window: &mut Window, cx: &mut App) {
    let device = device.nearest(&EngineId::ALIASMODE);
    on_profiles(window, cx, |screen, window, cx| {
        screen.pretend_fingerprint(device, window, cx);
    });
}

fn on_profiles(
    window: &mut Window,
    cx: &mut App,
    act: impl FnOnce(&mut ProfilesScreen, &mut Window, &mut Context<ProfilesScreen>),
) {
    let shell = Root::read(window, cx).view().clone().downcast::<Shell>();
    if let Ok(shell) = shell {
        let screen = shell.read(cx).profiles().clone();
        screen.update(cx, |screen, cx| act(screen, window, cx));
    }
}

fn on_extensions(
    window: &mut Window,
    cx: &mut App,
    act: impl FnOnce(&mut ExtensionsScreen, &mut Window, &mut Context<ExtensionsScreen>),
) {
    let shell = Root::read(window, cx).view().clone().downcast::<Shell>();
    if let Ok(shell) = shell {
        let screen = shell.read(cx).extensions().clone();
        screen.update(cx, |screen, cx| act(screen, window, cx));
    }
}

/// Extensions to add, to look at and to give to profiles.
fn extensions(scene: Scene, window: &mut Window, cx: &mut App) {
    match scene {
        Scene::ExtensionTicks => {
            let lists = Ui::global(cx).profiles.read(cx).lists();
            let ids = lists.profiles.iter().take(1).map(|card| card.id).collect();
            super::extensions::for_profiles(ids, window, cx);
        }
        Scene::ExtensionGive => {
            let first = Ui::global(cx).extensions.read(cx).cards().first();
            if let Some(id) = first.map(|card| card.id) {
                super::extensions::give(super::extensions::Gift::Extension(id), window, cx);
            }
        }
        Scene::ExtensionWaits => press(&["home", "down", "enter"], window, cx),
        _ => on_extensions(window, cx, |screen, window, cx| match scene {
            Scene::ExtensionAdd => screen.show_add(window, cx),
            Scene::ExtensionSets => screen.show_sets(window, cx),
            Scene::ExtensionReady => {
                screen.pretend_ready(Some("translate-web-pages"), window, cx);
            }
            _ => screen.pretend_ready(None, window, cx),
        }),
    }
}

fn agents(scene: Scene, window: &mut Window, cx: &mut App) {
    if matches!(scene, Scene::AgentConnect) {
        super::agents::pretend_new_key(window, cx);
        return;
    }
    let shell = Root::read(window, cx).view().clone().downcast::<Shell>();
    if let Ok(shell) = shell {
        let screen = shell.read(cx).agents().clone();
        screen.update(cx, |screen, cx| match scene {
            Scene::AgentAdd => screen.show_add(cx),
            _ => screen.pretend_journal(cx),
        });
    }
}

/// Profiles on their way into a file and out of it.
fn files(scene: Scene, window: &mut Window, cx: &mut App) {
    let lists = Ui::global(cx).profiles.read(cx).lists();
    let ids: Vec<ProfileId> = lists.profiles.iter().take(3).map(|card| card.id).collect();
    match scene {
        Scene::ExportQuestion => transfer::ask_to_export(ids, window, cx),
        Scene::ImportLocked => transfer::pretend_import(None, false, window, cx),
        Scene::ImportList | Scene::ImportProxy => {
            let profile = |(ix, card): (usize, &ProfileCard)| FileProfile {
                id: card.id,
                name: card.name.clone(),
                engine: (ix != 2).then(|| card.engine.clone()),
                has_data: true,
                is_here: ix == 1,
                is_in_trash: false,
            };
            let contents = FileContents {
                is_locked: false,
                made_at: 0,
                parts: FilePart::ALL.into(),
                profiles: lists
                    .profiles
                    .iter()
                    .take(5)
                    .enumerate()
                    .map(profile)
                    .collect(),
                new_routes: 3,
                new_extensions: vec!["uBlock Origin".to_owned()],
            };
            let has_list = matches!(scene, Scene::ImportProxy);
            transfer::pretend_import(Some(contents), has_list, window, cx);
        }
        Scene::CookiesLoad => {
            if let Some(id) = ids.first() {
                super::cookies::pretend(*id, window, cx);
            }
        }
        _ => {
            let transfer = Ui::global(cx).transfer.clone();
            transfer.update(cx, |transfer, cx| transfer.pretend(true, cx));
        }
    }
}

fn passwords(scene: Scene, window: &mut Window, cx: &mut App) {
    use super::profiles::password::{Work, run};
    let lists = Ui::global(cx).profiles.read(cx).lists();
    let find = |is_locked: bool| {
        let mut cards = lists.profiles.iter();
        let found = cards.find(|card| card.seal.is_some() && card.is_locked() == is_locked);
        found.map(|card| card.id).into_iter().collect()
    };
    match scene {
        Scene::PasswordUnlock => run(Work::Unlock, find(true), window, cx),
        Scene::PasswordGive => run(Work::Give, find(false), window, cx),
        Scene::PasswordChange => run(Work::Change, find(false), window, cx),
        // The rows are there after the next frame.
        _ => cx.defer(move |cx| {
            window::with_window(cx, |window, cx| {
                if matches!(scene, Scene::ProfileLocked) {
                    press(&["home", "enter"], window, cx);
                }
            });
        }),
    }
}

/// What keeps a profile from opening there.
fn problem_in(scene: Scene) -> LaunchProblem {
    match scene {
        Scene::ProxyQuestion => LaunchProblem::Proxy {
            hop: 0,
            reason: NetProblem::ServerSilent,
        },
        Scene::BareQuestion => LaunchProblem::Bare {
            is_sure: false,
            place: Some(warsaw()),
        },
        Scene::ForeignQuestion => LaunchProblem::ForeignExtensions {
            names: vec!["Proxy SwitchyOmega".to_owned()],
        },
        _ => smaller_computer(),
    }
}

/// The question that keeps the first profile from opening.
fn ask_about(problem: LaunchProblem, window: &mut Window, cx: &mut App) {
    let profiles = Ui::global(cx).profiles.clone();
    profiles.update(cx, |profiles, cx| profiles.pretend_failed(problem, cx));
    super::profiles::gate::ask_for_pictures(true, window, cx);
}

/// Draws a frame. Nobody asks a hidden window for one, and animations start with the first.
pub fn draw(cx: &mut App) {
    window::with_window(cx, |window, cx| window.draw(cx).clear(cx));
}

fn point_at(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let moved = MouseMoveEvent {
        position,
        ..MouseMoveEvent::default()
    };
    window.dispatch_event(PlatformInput::MouseMove(moved), cx);
}

fn right_click(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let press = MouseDownEvent {
        button: MouseButton::Right,
        position,
        ..MouseDownEvent::default()
    };
    window.dispatch_event(PlatformInput::MouseDown(press), cx);
}

/// Presses keys one after another, as a person would.
fn press(keys: &[&'static str], window: &mut Window, cx: &mut App) {
    let os = cx.platform_info().os;
    let keys = keys.iter();
    for key in keys.filter_map(|key| Keystroke::parse_with_os(key, os).ok()) {
        window.dispatch_keystroke(key, cx);
        window.draw(cx).clear(cx);
    }
}

/// Puts everything back that [`show`] has laid over the page.
pub fn clear(cx: &mut App) {
    let engines = Ui::global(cx).engines.clone();
    engines.update(cx, super::engines::EnginesStore::refresh);
    let profiles = Ui::global(cx).profiles.clone();
    profiles.update(cx, super::profiles::ProfilesStore::refresh);
    let wanted = Ui::global(cx).wanted_profiles.clone();
    wanted.update(cx, |wanted, cx| {
        *wanted = Some(String::new());
        cx.notify();
    });
    let proxies = Ui::global(cx).proxies.clone();
    proxies.update(cx, super::proxies::ProxiesStore::refresh);
    let extensions = Ui::global(cx).extensions.clone();
    extensions.update(cx, super::extensions::ExtensionsStore::refresh);
    let agents = Ui::global(cx).agents.clone();
    agents.update(cx, super::agents::AgentsStore::refresh);
    let transfer = Ui::global(cx).transfer.clone();
    transfer.update(cx, |transfer, cx| transfer.pretend(false, cx));
    let updates = Ui::global(cx).updates.clone();
    updates.update(cx, super::updates::UpdatesStore::refresh);
    set_notes(StartupNotes::default(), cx);
    set_dense(false, cx);
    window::with_window(cx, |window, cx| {
        press(&["escape", "escape", "escape"], window, cx);
        window.close_all_dialogs(cx);
        window.clear_notifications(cx);
    });
}

fn set_dense(dense: bool, cx: &mut App) {
    let list = hp_domain::settings::ProfileListSettings {
        dense,
        ..Default::default()
    };
    let settings = Ui::global(cx).settings.clone();
    settings.update(cx, |settings, cx| settings.set_profile_list(&list, cx));
}

fn set_notes(notes: StartupNotes, cx: &mut App) {
    Ui::global(cx).notes.clone().update(cx, |shown, cx| {
        *shown = notes;
        cx.notify();
    });
}

/// A window of `width` by `height` that is never shown and has nothing to do with the core.
fn open_beside<V: Render + 'static>(
    (width, height): (f32, f32),
    cx: &mut App,
    view: impl FnOnce(&mut Context<V>) -> V + 'static,
) -> Task<gpui_kit::Result<AnyWindowHandle>> {
    let options = WindowOptions {
        show: false,
        focus: false,
        ..WindowOptions::default()
    };
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        window.resize(size(px(width), px(height)));
        cx.new(view)
    });
    cx.spawn(async move |_| opening.await.map(|(window, _)| window))
}

/// The rows of profiles whose proxy has broken off or shows another address, or the question about
/// an open one.
fn break_a_proxy(scene: Scene, window: &mut Window, cx: &mut App) {
    let profiles = Ui::global(cx).profiles.clone();
    if matches!(scene, Scene::ProfileMoved) {
        profiles.update(cx, |profiles, cx| {
            profiles.pretend_new_addresses(1, 3, false, cx);
        });
        return press(&["home", "enter"], window, cx);
    }
    let route = profiles.update(cx, super::profiles::ProfilesStore::pretend_broken);
    if let (Scene::ProxyNow, Some(route)) = (scene, route) {
        let lists = super::profiles::entries::lists(cx);
        let given = RouteDistribute {
            profile_ids: lists.sessions.keys().copied().collect(),
            route_ids: vec![route],
        };
        super::profiles::gate::offer_now(&given, window, cx);
    }
}

/// A picture of the small window that tells of proxies.
#[derive(Debug, Clone, Copy)]
pub struct Small {
    pub name: &'static str,
    tells: Tells,
    moment: Moment,
    is_ticked: bool,
    has_long_names: bool,
}

#[derive(Debug, Clone, Copy)]
enum Tells {
    /// Of a proxy that has broken off.
    Stopped,
    /// Of one that has gone to another country, or that may be switched off.
    Moved { may_be_bare: bool },
    /// Of proxies with other addresses, and of profiles whose browsers still fit them or not.
    Changed {
        proxies: usize,
        profiles: usize,
        fits: bool,
    },
}

impl Small {
    pub const ALL: [Self; 18] = {
        const STOPPED: Tells = Tells::Stopped;
        const MOVED: Tells = Tells::Moved { may_be_bare: false };
        const UNSURE: Tells = Tells::Moved { may_be_bare: true };
        const ONE: Tells = Tells::changed(1, 1, true);
        const UNFIT: Tells = Tells::changed(1, 1, false);
        const MANY: Tells = Tells::changed(1, 8, false);
        const PROXIES: Tells = Tells::changed(5, 12, true);
        const PROXIES_UNFIT: Tells = Tells::changed(5, 12, false);
        [
            Self::new("broken-asks", STOPPED, Moment::Asks),
            Self::new("broken-long", STOPPED, Moment::Asks).with_long_names(),
            Self::new("broken-moved", MOVED, Moment::Asks),
            Self::new("broken-unsure", UNSURE, Moment::Asks),
            Self::new("broken-picks", STOPPED, Moment::Picks),
            Self::new("broken-works", STOPPED, Moment::Works),
            Self::new("broken-fails", STOPPED, Moment::Fails),
            Self::new("address-fits", ONE, Moment::Asks),
            Self::new("address-ticked", ONE, Moment::Asks).ticked(),
            Self::new("address-picks", ONE, Moment::Picks),
            Self::new("address-unfit", UNFIT, Moment::Asks),
            Self::new("address-works", UNFIT, Moment::Works),
            Self::new("address-works-ticked", UNFIT, Moment::Works).ticked(),
            Self::new("address-fails", UNFIT, Moment::Fails),
            Self::new("address-many", MANY, Moment::Asks).ticked(),
            Self::new("address-long", MANY, Moment::Asks).with_long_names(),
            Self::new("address-proxies", PROXIES, Moment::Asks).ticked(),
            Self::new("address-proxies-unfit", PROXIES_UNFIT, Moment::Asks),
        ]
    };

    const fn new(name: &'static str, tells: Tells, moment: Moment) -> Self {
        Self {
            name,
            tells,
            moment,
            is_ticked: false,
            has_long_names: false,
        }
    }

    const fn ticked(mut self) -> Self {
        self.is_ticked = true;
        self
    }

    const fn with_long_names(mut self) -> Self {
        self.has_long_names = true;
        self
    }

    /// Lets it happen, and tells to which proxies. The window of the program comes by itself then.
    pub fn happen(self, cx: &mut App) -> Vec<RouteId> {
        let store = Ui::global(cx).profiles.clone();
        store.update(cx, |store, cx| {
            if self.has_long_names {
                store.pretend_long_names();
            }
            match self.tells {
                Tells::Stopped => store.pretend_broken(cx).into_iter().collect(),
                Tells::Moved { may_be_bare } => {
                    let place = warsaw();
                    let why = CutReason::Moved { place, may_be_bare };
                    store.pretend_cut(why, cx).into_iter().collect()
                }
                Tells::Changed {
                    proxies,
                    profiles,
                    fits,
                } => store.pretend_new_addresses(proxies, profiles, fits, cx),
            }
        })
    }

    pub fn open(self, cx: &mut App) -> Task<gpui_kit::Result<AnyWindowHandle>> {
        let route_ids = self.happen(cx);
        let Self {
            tells,
            moment,
            is_ticked,
            ..
        } = self;
        let is_stopped = !matches!(tells, Tells::Changed { .. });
        let opening = open_beside(SIZE, cx, move |cx| {
            Broken::pretend(is_stopped, route_ids, moment, is_ticked, cx)
        });
        cx.spawn(async move |cx| {
            let window = opening.await?;
            if moment == Moment::Picks {
                window.update(cx, |_, window, cx| {
                    let view = Root::read(window, cx).view().clone();
                    if let Ok(broken) = view.downcast::<Broken>() {
                        broken.update(cx, |broken, cx| broken.pretend_pick(window, cx));
                    }
                })?;
            }
            Ok(window)
        })
    }
}

impl Tells {
    const fn changed(proxies: usize, profiles: usize, fits: bool) -> Self {
        Self::Changed {
            proxies,
            profiles,
            fits,
        }
    }
}

/// The window of the installer at one of its moments.
#[cfg(windows)]
pub fn open_setup(
    moment: &'static str,
    is_removal: bool,
    cx: &mut App,
) -> Task<gpui_kit::Result<AnyWindowHandle>> {
    use super::setup::{SIZE, Setup, Work};

    let folder = std::path::PathBuf::from(r"C:\Users\Alice\AppData\Local\Programs\HiddenPool");
    let work = if is_removal {
        Work::Remove { folder }
    } else {
        Work::Install {
            installer: std::path::PathBuf::new(),
            folder,
            size: Some(1),
        }
    };
    open_beside(SIZE, cx, move |cx| Setup::pretend(work, moment, cx))
}

pub fn draw_beside(window: AnyWindowHandle, cx: &mut App) {
    let _ = window.update(cx, |_, window, cx| window.draw(cx).clear(cx));
}

pub fn save_beside(window: AnyWindowHandle, path: &Path, cx: &mut App) -> anyhow::Result<()> {
    draw_beside(window, cx);
    window
        .update(cx, |_, window, _| window.render_to_image())??
        .save(path)?;
    let _ = window.update(cx, |_, window, _| window.remove_window());
    Ok(())
}

pub fn save_picture(path: &Path, cx: &mut App) -> anyhow::Result<()> {
    draw(cx);
    let picture = window::with_window(cx, |window, _| window.render_to_image());
    picture
        .ok_or_else(|| anyhow::anyhow!("the window is closed"))??
        .save(path)?;
    Ok(())
}
