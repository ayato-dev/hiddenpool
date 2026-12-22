//! A window for the made-up browser of the tests. It counts as visible, but it stands far
//! outside of every monitor and never takes the keyboard.

use std::sync::atomic::{AtomicBool, Ordering};

use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostQuitMessage,
    RegisterClassW, WM_CLOSE, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};
use ::windows::core::w;

use super::os_error;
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
