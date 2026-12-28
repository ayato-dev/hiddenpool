//! What the tests do with windows. The one of the made-up browser counts as visible, but it stands
//! far outside of every monitor and never takes the keyboard.

use std::sync::atomic::{AtomicBool, Ordering};

use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use ::windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, ICON_BIG, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SendMessageW, WM_CLOSE, WM_ENDSESSION, WM_GETICON, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};
use ::windows::core::w;

use super::browsers::{all_windows, windows_of};
use super::os_error;
use super::taskbar::{has_button, number_on};
use crate::PlatformError;

const FAR_AWAY: i32 = -32_000;

static STUBBORN: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn answer(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_CLOSE {
        if !STUBBORN.load(Ordering::Relaxed) {
            // SAFETY: the call takes a plain value.
            unsafe { PostQuitMessage(0) };
        }
        return LRESULT(0);
    }
    // SAFETY: the values are those Windows has just handed over.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// Shows the window and returns when it was asked to close. A `stubborn` one never does.
pub fn show_until_closed(stubborn: bool) -> Result<(), PlatformError> {
    STUBBORN.store(stubborn, Ordering::Relaxed);
    let class = WNDCLASSW {
        lpfnWndProc: Some(answer),
        lpszClassName: w!("HiddenPoolFakeBrowser"),
        ..WNDCLASSW::default()
    };
    // SAFETY: the class and its name live to the end of the call and of the program.
    unsafe { RegisterClassW(&raw const class) };
    // SAFETY: the class is registered; the other pointers are absent.
    unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("fake"),
            WS_POPUP | WS_VISIBLE,
            FAR_AWAY,
            FAR_AWAY,
            10,
            10,
            None,
            None,
            None,
            None,
        )
    }
    .map_err(|e| os_error("CreateWindowExW", &e))?;
    let mut message = MSG::default();
    // SAFETY: `message` is writable; the window belongs to this thread.
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
        // SAFETY: the message is the one just received.
        unsafe { DispatchMessageW(&raw const message) };
    }
    Ok(())
}

/// What a window has in the taskbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Worn {
    /// Of its button, if that is one of ours.
    pub number: Option<u32>,
    /// The icon it was given; 0 without one.
    pub icon: isize,
}

/// What the windows of these processes wear, those with the lowest number first.
pub fn worn_by(pids: &[u32]) -> Vec<Worn> {
    // SAFETY: a thread that has chosen otherwise already keeps its choice.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let windows = windows_of(pids).filter(|window| has_button(*window));
    let worn = windows.map(|window| Worn {
        number: number_on(window),
        icon: icon_on(window),
    });
    let mut worn: Vec<_> = worn.collect();
    worn.sort_unstable();
    worn
}

pub(super) fn icon_on(window: HWND) -> isize {
    let big = Some(WPARAM(ICON_BIG as usize));
    // SAFETY: takes plain values; a window that has gone answers with nothing.
    unsafe { SendMessageW(window, WM_GETICON, big, None) }.0
}

/// Tells a program what Windows tells it when it shuts down.
pub fn end_session(pid: u32) {
    for (_, window) in all_windows().into_iter().filter(|(owner, _)| *owner == pid) {
        // SAFETY: a window that has gone meanwhile only makes the call fail.
        let _ = unsafe { PostMessageW(Some(window), WM_ENDSESSION, WPARAM(1), LPARAM(0)) };
    }
}
