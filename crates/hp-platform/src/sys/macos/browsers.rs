//! The windows of other programs. Without a permission of the person one may only look where
//! they are, hide a whole program and ask it to quit; and that is enough.

use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication};
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::{
    CGWindowListCopyWindowInfo, CGWindowListOption, kCGWindowBounds, kCGWindowLayer,
    kCGWindowOwnerPID,
};

use super::process::{ids, parent, signal};

/// The layer of ordinary windows; menus, tips and the Dock are above.
const ORDINARY: i64 = 0;
/// Browsers keep windows of a few dots for themselves, and before macOS 27 every program has some
/// as wide as the monitor for the bar of its menu. Those for people are never smaller than this.
const SMALLEST: (f64, f64) = (200., 100.);

type Window = CFDictionary<CFString, CFType>;

/// Whether any of these processes has a window. It may lie in the Dock or on another desktop.
#[must_use]
pub fn has_window(pids: &[u32]) -> bool {
    let pids = ids(pids);
    let options = CGWindowListOption::OptionAll;
    let Some(windows) = CGWindowListCopyWindowInfo(options, 0) else {
        // Nobody is signed in at the screen.
        return false;
    };
    // SAFETY: the answer is documented as a list of dictionaries with these keys.
    let windows: CFRetained<CFArray<Window>> = unsafe { CFRetained::cast_unchecked(windows) };
    windows.iter().any(|window| {
        let number = |key: &CFString| window.get(key)?.downcast_ref::<CFNumber>()?.as_i64();
        // SAFETY: all of them are constants of the system.
        let (layer, owner, place) = unsafe { (kCGWindowLayer, kCGWindowOwnerPID, kCGWindowBounds) };
        let is_for_people = || {
            let place = window.get(place)?.downcast::<CFDictionary>().ok()?;
            // SAFETY: the place of a window is documented as words with numbers.
            let place: CFRetained<CFDictionary<CFString, CFNumber>> =
                unsafe { CFRetained::cast_unchecked(place) };
            let side = |name| place.get(&CFString::from_static_str(name))?.as_f64();
            Some(side("Width")? >= SMALLEST.0 && side("Height")? >= SMALLEST.1)
        };
        number(layer) == Some(ORDINARY)
            && is_for_people() == Some(true)
            && number(owner)
                .and_then(|pid| libc::pid_t::try_from(pid).ok())
                .is_some_and(|pid| pids.contains(&pid))
    })
}

/// Those of the processes that the person sees as programs. The helpers of a browser are not.
fn programs(pids: &[u32]) -> impl Iterator<Item = objc2::rc::Retained<NSRunningApplication>> {
    ids(pids)
        .into_iter()
        .filter_map(NSRunningApplication::runningApplicationWithProcessIdentifier)
        .filter(|one| one.activationPolicy() != NSApplicationActivationPolicy::Prohibited)
}

/// Asks the programs to quit, as the last line of their menus does: on a Mac a program goes on
/// without windows.
pub fn close_windows(pids: &[u32]) {
    let mut has_asked = false;
    for program in programs(pids) {
        has_asked |= program.terminate();
    }
    if has_asked {
        return;
    }
    // Without a window it is not a program for the system. Its helpers have to outlive it: they
    // write its data down.
    let pids = ids(pids);
    let is_helper = |pid| parent(pid).is_some_and(|parent| pids.contains(&parent));
    for pid in pids.iter().copied().filter(|pid| !is_helper(*pid)) {
        if let Err(error) = signal(pid, libc::SIGTERM) {
            tracing::debug!(%error, "a program cannot be asked to quit");
        }
    }
}

/// Hides the programs with all their windows.
pub fn put_windows_aside(pids: &[u32]) {
    for program in programs(pids) {
        if !program.isHidden() {
            program.hide();
        }
    }
}
