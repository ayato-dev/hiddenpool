//! What a person can do from the keyboard anywhere in the window (07 §21.2). One table feeds
//! the key bindings, the command palette, the tooltips and the list of shortcuts.

use std::rc::Rc;

use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate, SharedString, actions};

use super::section::Section;

actions!(
    hiddenpool,
    [
        OpenProfiles,
        OpenRoutes,
        OpenExtensions,
        OpenEngines,
        OpenAgents,
        OpenSettings,
        OpenPalette,
        FocusSearch,
        NextRegion,
        ShowShortcuts,
        SwitchTheme,
        CopyReport,
        Quit,
        NewProfile,
        OpenFile,
        RenameProfile,
        CopyProfile,
        LaunchProfile,
        PinProfile,
        CopyProfileId,
        TrashProfile,
        UndoChange,
        ChooseAll,
        NewProxy,
        LockProfiles,
        NewExtension,
        CheckProxies,
        RenameProxy,
        DeleteProxies,
        StopAgents,
    ]
);

#[cfg(target_os = "macos")]
actions!(
    hiddenpool,
    [
        OpenAbout,
        HideProgram,
        HideOthers,
        CloseWindow,
        MinimizeWindow
    ]
);

/// As in the file manager of the system.
#[cfg(windows)]
pub const DELETE: &str = "delete";
#[cfg(target_os = "macos")]
pub const DELETE: &str = "secondary-backspace";

/// Whether the key deletes. The one with this name on a Mac is the backspace of the others.
pub fn is_delete(key: &str) -> bool {
    key == "delete" || cfg!(target_os = "macos") && key == "backspace"
}

/// The context of the profiles page and that of the list on it.
pub const PROFILES: &str = "Profiles";
pub const PROFILE_LIST: &str = "ProfileList";
/// The same for the proxies.
pub const PROXIES: &str = "Proxies";
pub const EXTENSIONS: &str = "Extensions";
pub const PROXY_LIST: &str = "ProxyList";

/// How the keys that go with others are called on the keyboard.
const SECONDARY: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};
const ALT: &str = if cfg!(target_os = "macos") {
    "Option"
} else {
    "Alt"
};

pub struct Shortcut {
    /// Where the keys work; `None` is anywhere.
    context: Option<&'static str>,
    /// In the notation of GPUI, for the physical keys of a US keyboard. `secondary` is `Ctrl`,
    /// and `Cmd` on a Mac.
    keys: &'static str,
    /// The key of its name in the texts.
    pub name: &'static str,
    action: fn() -> Box<dyn Action>,
}

macro_rules! shortcut {
    ($keys:expr, $name:literal, $action:ident) => {
        shortcut!($keys, $name, $action, None)
    };
    ($keys:expr, $name:literal, $action:ident in $context:ident) => {
        shortcut!($keys, $name, $action, Some($context))
    };
    ($keys:expr, $name:literal, $action:ident, $context:expr) => {
        Shortcut {
            context: $context,
            keys: $keys,
            name: $name,
            action: || Box::new($action),
        }
    };
}

pub const SHORTCUTS: &[Shortcut] = &[
    shortcut!("secondary-1", "section.profiles", OpenProfiles),
    shortcut!("secondary-2", "section.routes", OpenRoutes),
    shortcut!("secondary-3", "section.extensions", OpenExtensions),
    shortcut!("secondary-4", "section.engines", OpenEngines),
    shortcut!("secondary-5", "section.agents", OpenAgents),
    shortcut!("secondary-,", "section.settings", OpenSettings),
    shortcut!("secondary-k", "shortcuts.palette", OpenPalette),
    shortcut!("secondary-f", "shortcuts.search", FocusSearch),
    shortcut!("f6", "shortcuts.region", NextRegion),
    shortcut!("secondary-/", "shortcuts.help", ShowShortcuts),
    shortcut!("secondary-shift-l", "password.lock_all", LockProfiles),
    shortcut!("secondary-q", "shortcuts.quit", Quit),
    #[cfg(target_os = "macos")]
    shortcut!("secondary-w", "window.close", CloseWindow),
    #[cfg(target_os = "macos")]
    shortcut!("secondary-m", "window.minimize", MinimizeWindow),
    #[cfg(target_os = "macos")]
    shortcut!("secondary-h", "menu.hide", HideProgram),
    #[cfg(target_os = "macos")]
    shortcut!("secondary-alt-h", "menu.hide_others", HideOthers),
    shortcut!("secondary-n", "profiles.new", NewProfile in PROFILES),
    shortcut!("secondary-z", "profiles.undo", UndoChange in PROFILES),
    shortcut!("secondary-o", "transfer.open", OpenFile in PROFILES),
    shortcut!("secondary-enter", "profiles.launch", LaunchProfile in PROFILE_LIST),
    shortcut!("f2", "profiles.rename", RenameProfile in PROFILE_LIST),
    shortcut!("secondary-d", "profiles.copy", CopyProfile in PROFILE_LIST),
    shortcut!("secondary-p", "profiles.pin", PinProfile in PROFILE_LIST),
    shortcut!("secondary-shift-c", "profiles.copy_id", CopyProfileId in PROFILE_LIST),
    shortcut!(DELETE, "profiles.trash", TrashProfile in PROFILE_LIST),
    shortcut!("secondary-a", "profiles.choose_all", ChooseAll in PROFILE_LIST),
    shortcut!("secondary-n", "proxies.add", NewProxy in PROXIES),
    shortcut!("secondary-n", "extensions.add", NewExtension in EXTENSIONS),
    shortcut!("secondary-r", "proxies.check", CheckProxies in PROXY_LIST),
    shortcut!("f2", "proxies.open", RenameProxy in PROXY_LIST),
    shortcut!(DELETE, "proxies.delete", DeleteProxies in PROXY_LIST),
    shortcut!("secondary-a", "proxies.choose_all", ChooseAll in PROXY_LIST),
];

impl Shortcut {
    /// Whether these keys do the same as `action`.
    pub fn runs(&self, action: &dyn Action) -> bool {
        (self.action)().partial_eq(action)
    }

    /// Whether these keys do anything on the page of `section`.
    pub fn works_in(&self, section: Section) -> bool {
        match self.context {
            None => true,
            Some(PROFILES | PROFILE_LIST) => section == Section::Profiles,
            Some(EXTENSIONS) => section == Section::Extensions,
            Some(_) => section == Section::Routes,
        }
    }

    /// The keys as people write them: `Ctrl+,`, and `Cmd+,` on a Mac.
    pub fn label(&self) -> SharedString {
        let parts = self.keys.split('-').map(|part| match part {
            "secondary" => SECONDARY.to_owned(),
            // So it is called on the keyboards of a Mac.
            "backspace" => "Delete".to_owned(),
            "alt" => ALT.to_owned(),
            _ => {
                let mut letters = part.chars();
                let first = letters.next().map(|letter| letter.to_ascii_uppercase());
                first.into_iter().chain(letters).collect()
            }
        });
        parts.collect::<Vec<String>>().join("+").into()
    }
}

/// The action that opens `section`.
pub fn open(section: Section) -> Box<dyn Action> {
    match section {
        Section::Profiles => Box::new(OpenProfiles),
        Section::Routes => Box::new(OpenRoutes),
        Section::Extensions => Box::new(OpenExtensions),
        Section::Engines => Box::new(OpenEngines),
        Section::Agents => Box::new(OpenAgents),
        Section::Settings => Box::new(OpenSettings),
    }
}

/// The keys that open `section`.
pub fn keys_of(section: Section) -> Option<SharedString> {
    keys_for(section.name_key())
}

/// The keys of the shortcut with this name.
pub fn keys_for(name: &str) -> Option<SharedString> {
    SHORTCUTS
        .iter()
        .find(|shortcut| shortcut.name == name)
        .map(Shortcut::label)
}

/// Binds the shortcuts and keeps them on the same physical keys when the keyboard layout
/// changes. Call after gpui-kit has bound the keys of its own components.
pub fn init(cx: &mut App) {
    let of_the_kit: Vec<KeyBinding> = cx.key_bindings().borrow().bindings().cloned().collect();
    bind(cx);
    cx.on_keyboard_layout_change(move |cx| {
        cx.clear_key_bindings();
        cx.bind_keys(of_the_kit.iter().cloned());
        bind(cx);
    })
    .detach();
}

fn bind(cx: &mut App) {
    let bindings: Vec<KeyBinding> = SHORTCUTS
        .iter()
        .filter_map(|shortcut| {
            // With `true` GPUI finds the character the current layout has on the same
            // physical key, so `Ctrl+,` works in a Russian layout, where that key is «б».
            let context = shortcut
                .context
                .and_then(|context| KeyBindingContextPredicate::parse(context).ok())
                .map(Rc::new);
            KeyBinding::load(shortcut.keys, (shortcut.action)(), context, true, None, cx)
                .inspect_err(|e| tracing::error!(keys = shortcut.keys, error = %e, "bad keys"))
                .ok()
        })
        .collect();
    cx.bind_keys(bindings);
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn no_two_shortcuts_share_keys() {
        for section in Section::ALL {
            let here = SHORTCUTS
                .iter()
                .filter(|shortcut| shortcut.works_in(section));
            let mut seen = HashSet::new();
            assert!(
                here.into_iter().all(|shortcut| seen.insert(shortcut.keys)),
                "{section:?}"
            );
        }
    }

    #[test]
    fn every_section_has_keys_written_as_people_write_them() {
        for section in Section::ALL {
            assert!(keys_of(section).is_some_and(|keys| keys.starts_with(SECONDARY)));
        }
        let settings = if cfg!(target_os = "macos") {
            "Cmd+,"
        } else {
            "Ctrl+,"
        };
        assert_eq!(keys_of(Section::Settings).unwrap(), settings);
    }

    #[test]
    fn a_section_opens_with_the_action_its_keys_are_bound_to() {
        for section in Section::ALL {
            let shortcut = SHORTCUTS
                .iter()
                .find(|shortcut| shortcut.name == section.name_key())
                .unwrap();
            assert!(shortcut.runs(&*open(section)), "{section:?}");
        }
    }
}
