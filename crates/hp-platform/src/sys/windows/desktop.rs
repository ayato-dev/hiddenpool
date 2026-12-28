//! What the interface needs to know about the person's Windows.

use std::ffi::{OsStr, OsString};
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};

use ::windows::Win32::Foundation::HANDLE;
use ::windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
use ::windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use ::windows::Win32::System::Shutdown::ShutdownBlockReasonCreate;
use ::windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use ::windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, SHOW_WINDOW_CMD, SW_HIDE, SW_SHOWNORMAL,
};
use ::windows::core::{PCWSTR, w};

use super::browsers::windows_of;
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

/// The build of Windows, for example `26100`.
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
    execute(program, arguments, SEE_MASK_NOASYNC, SW_SHOWNORMAL).map(|_| ())
}

/// Runs a program without a window, waits until it has ended and tells its code. Blocks the
/// thread.
pub fn run(program: &Path, arguments: &[OsString]) -> Result<u32, PlatformError> {
    run_as(program, arguments, SW_HIDE)
}

/// Runs a program as if the person had started it, until its end.
pub(super) fn run_shown(program: &Path, arguments: &[OsString]) -> Result<u32, PlatformError> {
    run_as(program, arguments, SW_SHOWNORMAL)
}

fn run_as(
    program: &Path,
    arguments: &[OsString],
    shown: SHOW_WINDOW_CMD,
) -> Result<u32, PlatformError> {
    let mask = SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS;
    let process = execute(program, arguments, mask, shown)?;
    // SAFETY: Windows has just given this handle to us, and nobody else closes it.
    let process = unsafe { OwnedHandle::from_raw_handle(process.0) };
    let handle = HANDLE(process.as_raw_handle());
    let mut code = 0;
    // SAFETY: the handle is open for as long as `process` lives, and `code` outlives the call.
    unsafe {
        WaitForSingleObject(handle, INFINITE);
        GetExitCodeProcess(handle, &raw mut code)
    }
    .map_err(|e| os_error("GetExitCodeProcess", &e))?;
    Ok(code)
}

/// The handle is there only when `mask` asks for it.
fn execute(
    program: &Path,
    arguments: &[OsString],
    mask: u32,
    shown: SHOW_WINDOW_CMD,
) -> Result<HANDLE, PlatformError> {
    // Asked here because Windows would go looking for a program that is not there.
    program.metadata()?;
    let line: Vec<String> = arguments.iter().map(|argument| quoted(argument)).collect();
    let program = wide_os(program.as_os_str());
    let line = wide(&line.join(" "));
    let mut request = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or_default(),
        fMask: SEE_MASK_FLAG_NO_UI | mask,
        lpVerb: w!("open"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(line.as_ptr()),
        nShow: shown.0,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: `request` holds its own size, and both strings are NUL-terminated and outlive the
    // call, which with `SEE_MASK_NOASYNC` is over when it returns.
    unsafe { ShellExecuteExW(&raw mut request) }.map_err(|e| os_error("ShellExecuteExW", &e))?;
    Ok(request.hProcess)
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

/// Tells Windows why it has to wait for this program before it shuts down. After some seconds it
/// shows that to the person, as long as a window of the program is visible. Call on the thread of
/// the windows.
pub fn explain_shutdown(reason: &str) {
    let reason = wide(reason);
    for window in windows_of(&[std::process::id()]) {
        // SAFETY: the text is NUL-terminated and outlives the call, which fails for a window that
        // has gone or belongs to another thread.
        let told = unsafe { ShutdownBlockReasonCreate(window, PCWSTR(reason.as_ptr())) };
        if let Err(error) = told {
            tracing::debug!(%error, "Windows is not told why it has to wait");
        }
    }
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
    fn windows_is_told_why_it_has_to_wait() {
        use ::windows::Win32::System::Shutdown::ShutdownBlockReasonQuery;
        use ::windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
            WS_VISIBLE,
        };
        use ::windows::core::PWSTR;

        let style = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let (class, place) = (w!("STATIC"), -32_000);
        // SAFETY: the class is one of the system; the other pointers are absent.
        let window = unsafe {
            let shown = WS_POPUP | WS_VISIBLE;
            CreateWindowExW(
                style, class, None, shown, place, place, 10, 10, None, None, None, None,
            )
        };
        let window = window.unwrap();
        explain_shutdown("Закрываем");
        let mut told = [0; 64];
        let mut length = 64;
        // SAFETY: the buffer is writable, its length goes along, and the window is of this thread.
        unsafe {
            let place = Some(PWSTR(told.as_mut_ptr()));
            ShutdownBlockReasonQuery(window, place, &raw mut length).unwrap();
            DestroyWindow(window).unwrap();
        }
        let told = told.iter().copied().take_while(|unit| *unit != 0);
        let told: Vec<u16> = told.collect();
        assert_eq!(String::from_utf16_lossy(&told), "Закрываем");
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
    fn a_program_is_waited_for_and_tells_its_code() {
        let shell = std::env::var_os("ComSpec").unwrap();
        let code = run(Path::new(&shell), &["/c".into(), "exit 7".into()]);
        assert_eq!(code.unwrap(), 7);
    }

    #[test]
    fn a_missing_program_is_reported_without_asking_windows() {
        let missing = Path::new(r"C:\definitely\missing\hiddenpool.exe");
        let error = launch(missing, &[]).unwrap_err();
        assert!(matches!(error, PlatformError::Io(_)), "{error}");
    }
}
