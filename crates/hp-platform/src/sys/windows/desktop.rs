//! What the interface needs to know about the person's Windows.

use ::windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
use ::windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

use super::registry::{self, Hive};

/// `LOCALE_NAME_MAX_LENGTH`, the terminator included.
const LOCALE_NAME_LENGTH: usize = 85;
const PERSONALIZE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const VERSION_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

/// The language Windows shows its own interface in, as a tag such as `ru-RU`.
#[must_use]
pub fn ui_language() -> Option<String> {
    // SAFETY: the call takes nothing and only reads a user setting.
    let language = unsafe { GetUserDefaultUILanguage() };
    let mut buffer = [0u16; LOCALE_NAME_LENGTH];
    // SAFETY: the buffer is writable and its length goes with it; a LANGID with the default
    // sort order is a valid LCID.
    let written = unsafe { LCIDToLocaleName(u32::from(language), Some(&mut buffer), 0) };
    let length = usize::try_from(written).ok()?.checked_sub(1)?;
    Some(String::from_utf16_lossy(&buffer[..length]))
}

/// Whether the taskbar is dark: tray icons are drawn on it, and its colour is a setting apart
/// from the colour of the windows. Windows starts with a dark one.
#[must_use]
pub fn taskbar_is_dark() -> bool {
    let light = registry::read_dword(Hive::CurrentUser, PERSONALIZE_KEY, "SystemUsesLightTheme");
    !matches!(light, Ok(Some(1)))
}

/// The build of Windows, for example `26300`.
#[must_use]
pub fn windows_build() -> Option<String> {
    registry::read_string(Hive::LocalMachine, VERSION_KEY, "CurrentBuild")
        .ok()
        .flatten()
}

/// Lets another process of this person bring its window to the front once. Windows gives that
/// right only to the program the person has just started, which a second launch passes on.
pub fn hand_over_foreground() {
    // SAFETY: the call takes a constant and changes nothing in this process. It fails when
    // this process has no such right itself, and then there is nothing to pass on.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}
