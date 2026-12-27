//! The windows of other programs.

use std::collections::HashSet;

use ::windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use ::windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WM_CLOSE,
};
use ::windows::core::BOOL;

/// The visible top-level windows, each with the process it belongs to.
fn windows() -> Vec<(u32, HWND)> {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `EnumWindows` hands back the pointer to the list below, which outlives it.
        let found = unsafe { &mut *(found.0 as *mut Vec<(u32, HWND)>) };
        let mut pid = 0;
        // SAFETY: a window that has just gone makes both calls answer with nothing.
        let visible = unsafe {
            GetWindowThreadProcessId(window, Some(&raw mut pid));
            IsWindowVisible(window).as_bool()
        };
        if visible {
            found.push((pid, window));
        }
        true.into()
    }
    let mut found: Vec<(u32, HWND)> = Vec::new();
    // SAFETY: the callback gets the pointer only while this call runs.
    let _ = unsafe { EnumWindows(Some(look), LPARAM((&raw mut found) as isize)) };
    found
}

fn windows_of(pids: &[u32]) -> impl Iterator<Item = HWND> {
    let all = windows().into_iter();
    all.filter(|(pid, _)| pids.contains(pid))
        .map(|(_, window)| window)
}

/// The processes with a visible window.
#[must_use]
pub fn owners_of_windows() -> HashSet<u32> {
    windows().into_iter().map(|(pid, _)| pid).collect()
}

/// Asks the windows of these processes to close, as the cross in their corner does.
pub fn close_windows(pids: &[u32]) {
    for window in windows_of(pids) {
        // SAFETY: a window that has gone meanwhile only makes the call fail.
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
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
