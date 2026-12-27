//! The windows of other programs.

use std::collections::HashSet;

use ::windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use ::windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
    SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WM_CLOSE,
    WM_COMMAND,
};
use ::windows::core::BOOL;

/// The top-level windows, each with the process it belongs to. Most of them nobody sees.
pub(super) fn all_windows() -> Vec<(u32, HWND)> {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `EnumWindows` hands back the pointer to the list below, which outlives it.
        let found = unsafe { &mut *(found.0 as *mut Vec<(u32, HWND)>) };
        let mut pid = 0;
        // SAFETY: a window that has just gone makes the call answer with nothing.
        unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
        found.push((pid, window));
        true.into()
    }
    let mut found: Vec<(u32, HWND)> = Vec::new();
    // SAFETY: the callback gets the pointer only while this call runs.
    let _ = unsafe { EnumWindows(Some(look), LPARAM((&raw mut found) as isize)) };
    found
}

fn visible_windows() -> impl Iterator<Item = (u32, HWND)> {
    let all = all_windows().into_iter();
    // SAFETY: a window that has gone meanwhile is not visible.
    all.filter(|(_, window)| unsafe { IsWindowVisible(*window) }.as_bool())
}

/// The visible windows of these processes.
pub(super) fn windows_of(pids: &[u32]) -> impl Iterator<Item = HWND> {
    visible_windows()
        .filter(|(pid, _)| pids.contains(pid))
        .map(|(_, window)| window)
}

/// The processes with a visible window.
#[must_use]
pub fn owners_of_windows() -> HashSet<u32> {
    visible_windows().map(|(pid, _)| pid).collect()
}

/// Whether the window belongs to Chromium.
fn is_of_chromium(window: HWND) -> bool {
    let mut class = [0; 64];
    // SAFETY: the buffer is writable, and its length goes along.
    let length = unsafe { GetClassNameW(window, &mut class) };
    let class = &class[..usize::try_from(length).unwrap_or_default()];
    String::from_utf16_lossy(class).starts_with("Chrome_WidgetWin_")
}

/// Asks these processes to close. Chromium takes windows that are closed one after another for
/// closed for good, and only the last one would come back at the next start: it gets the command
/// "Exit" of its menu. The others get what the cross in their corner sends.
pub fn close_windows(pids: &[u32]) {
    /// `IDC_EXIT` in the sources of Chromium 159.
    const EXIT: usize = 34031;
    for window in windows_of(pids) {
        let (message, command) = if is_of_chromium(window) {
            (WM_COMMAND, EXIT)
        } else {
            (WM_CLOSE, 0)
        };
        // SAFETY: a window that has gone meanwhile only makes the call fail.
        let _ = unsafe { PostMessageW(Some(window), message, WPARAM(command), LPARAM(0)) };
    }
}

/// Moves the windows of these processes beside every screen.
pub fn put_windows_aside(pids: &[u32]) {
    const ASIDE: i32 = -32_000;
    let how = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    for window in windows_of(pids) {
        // SAFETY: a window that has gone meanwhile only makes the call fail.
        let _ = unsafe { SetWindowPos(window, None, ASIDE, ASIDE, 0, 0, how) };
    }
}
