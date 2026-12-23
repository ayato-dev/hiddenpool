//! What the interface needs to know about the person's Windows.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use ::windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
use ::windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use ::windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL,
};
use ::windows::core::{PCWSTR, w};

use super::registry::{self, Hive};
use super::{os_error, wide, wide_os};
use crate::PlatformError;

/// `LOCALE_NAME_MAX_LENGTH`, the terminator included.
const LOCALE_NAME_LENGTH: usize = 85;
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

/// The build of Windows, for example `26300`.
#[must_use]
pub fn windows_build() -> Option<String> {
    registry::read_string(Hive::LocalMachine, VERSION_KEY, "CurrentBuild")
        .ok()
        .flatten()
}

/// Plays a sound held in memory as a WAV file, without waiting for its end. A new sound cuts
/// off the previous one.
pub fn play_sound(wav: &'static [u8]) {
    // SAFETY: with `SND_MEMORY` the pointer is the WAV data itself. Windows reads it after the
    // call returns, and the data lives as long as the program.
    let played = unsafe {
        PlaySoundW(
            PCWSTR(wav.as_ptr().cast()),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        )
    };
    if !played.as_bool() {
        tracing::debug!("the sound was not played");
    }
}

/// A file that comes with the program.
#[must_use]
pub fn beside(program: &Path, name: &str) -> PathBuf {
    program.with_file_name(name)
}

/// Starts a program the way Explorer does: on its own, not as a child of this process. Shows
/// nothing itself; a failure is for the caller to report.
pub fn launch(program: &Path, arguments: &[OsString]) -> Result<(), PlatformError> {
    // Asked here because Windows would go looking for a program that is not there.
    program.metadata()?;
    let line: Vec<String> = arguments.iter().map(|argument| quoted(argument)).collect();
    let program = wide_os(program.as_os_str());
    let line = wide(&line.join(" "));
    let mut request = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or_default(),
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpVerb: w!("open"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(line.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: `request` holds its own size, and both strings are NUL-terminated and outlive the
    // call, which with `SEE_MASK_NOASYNC` is over when it returns.
    unsafe { ShellExecuteExW(&raw mut request) }.map_err(|e| os_error("ShellExecuteExW", &e))
}

/// One argument as programs read it back from a command line: backslashes count only in front
/// of a quote.
pub(super) fn quoted(argument: &OsStr) -> String {
    let argument = argument.to_string_lossy();
    if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
        return argument.into_owned();
    }
    let mut line = String::from('"');
    let mut backslashes = 0;
    for letter in argument.chars() {
        match letter {
            '\\' => backslashes += 1,
            '"' => {
                line.extend(std::iter::repeat_n('\\', backslashes + 1));
                backslashes = 0;
            }
            _ => backslashes = 0,
        }
        line.push(letter);
    }
    line.extend(std::iter::repeat_n('\\', backslashes));
    line.push('"');
    line
}

/// Lets another process of this person bring its window to the front once. Windows gives that
/// right only to the program the person has just started, which a second launch passes on.
pub fn hand_over_foreground() {
    // SAFETY: the call takes a constant and changes nothing in this process. It fails when
    // this process has no such right itself, and then there is nothing to pass on.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_tells_its_language_and_build() {
        let language = ui_language().unwrap();
        assert!(
            language.len() >= 2 && !language.contains('\0'),
            "{language}"
        );
        assert!(windows_build().unwrap().parse::<u32>().is_ok());
    }

    #[test]
    fn arguments_survive_the_command_line() {
        let line = |argument: &str| quoted(OsStr::new(argument));
        assert_eq!(line("--background"), "--background");
        assert_eq!(line(""), r#""""#);
        assert_eq!(line(r"C:\my data"), r#""C:\my data""#);
        assert_eq!(line(r"C:\my data\"), r#""C:\my data\\""#);
        assert_eq!(line(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(line(r#"a b\"c"#), r#""a b\\\"c""#);
    }

    #[test]
    fn a_missing_program_is_reported_without_asking_windows() {
        let missing = Path::new(r"C:\definitely\missing\hiddenpool.exe");
        let error = launch(missing, &[]).unwrap_err();
        assert!(matches!(error, PlatformError::Io(_)), "{error}");
    }
}
