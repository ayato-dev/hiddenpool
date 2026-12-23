//! The windows of other programs.

use std::collections::HashSet;

use ::windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use ::windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WM_CLOSE,
};
use ::windows::core::BOOL;

/// The visible top-level windows of these processes.
fn windows_of(pids: &HashSet<u32>) -> Vec<HWND> {
    struct Search<'a> {
        pids: &'a HashSet<u32>,
        found: Vec<HWND>,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `EnumWindows` hands back the pointer to the search below, which outlives it.
        let search = unsafe { &mut *(search.0 as *mut Search<'_>) };
        let mut pid = 0;
        // SAFETY: a window that has just gone makes both calls answer with nothing.
        let visible = unsafe {
            GetWindowThreadProcessId(window, Some(&raw mut pid));
            IsWindowVisible(window).as_bool()
        };
        if visible && search.pids.contains(&pid) {
            search.found.push(window);
        }
        true.into()
    }
    let mut search = Search {
        pids,
        found: Vec::new(),
    };
    // SAFETY: the callback gets the pointer only while this call runs.
    let _ = unsafe { EnumWindows(Some(look), LPARAM((&raw mut search) as isize)) };
    search.found
}

pub fn has_window(pids: &[u32]) -> bool {
    !windows_of(&pids.iter().copied().collect()).is_empty()
}

/// Asks the windows of these processes to close, as the cross in their corner does.
pub fn close_windows(pids: &[u32]) {
    for window in windows_of(&pids.iter().copied().collect()) {
        // SAFETY: a window that has gone meanwhile only makes the call fail.
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// Moves the windows of these processes beside every screen.
pub fn put_windows_aside(pids: &[u32]) {
    const ASIDE: i32 = -32_000;
    let how = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    for window in windows_of(&pids.iter().copied().collect()) {
        // SAFETY: a window that has gone meanwhile only makes the call fail.
        let _ = unsafe { SetWindowPos(window, None, ASIDE, ASIDE, 0, 0, how) };
    }
}
