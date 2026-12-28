//! A window for the made-up browser of the tests. It counts as visible, but it stands far
//! outside of every monitor and never takes the keyboard.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSBackingStoreType, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};

use super::browsers::programs;
use super::event_loop;
use crate::PlatformError;

const FAR_AWAY: f64 = -32_000.0;

struct Mood {
    is_stubborn: bool,
    /// The person would rather stay when it is asked for the first time, and closes the window then.
    stays: Cell<bool>,
}

define_class!(
    // SAFETY: the parent asks nothing of its children, and there is no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Mood]
    struct Delegate;

    // SAFETY: the protocol asks nothing.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the method has the signature of the protocol.
    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, app: &NSApplication) -> NSApplicationTerminateReply {
            if self.ivars().stays.take() {
                // None for people is as small as this.
                for window in app.windows() {
                    window.setContentSize(NSSize::new(1.0, 1.0));
                }
            } else if !self.ivars().is_stubborn {
                event_loop::end();
            }
            // The loop ends by itself: this way the caller goes on instead of the process ending.
            NSApplicationTerminateReply::TerminateCancel
        }
    }
);

impl Delegate {
    fn new(main: MainThreadMarker, mood: Mood) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(mood);
        // SAFETY: the signature is that of `init` of `NSObject`.
        unsafe { msg_send![super(this), init] }
    }
}

/// The names the system shows for these processes, in the Dock too.
pub fn names_of(pids: &[u32]) -> Vec<String> {
    let names = programs(pids).filter_map(|program| program.localizedName());
    names.map(|name| name.to_string()).collect()
}

/// Shows the window and returns when it was asked to close. A `stubborn` one never does.
pub fn show_until_closed(stubborn: bool) -> Result<(), PlatformError> {
    show(stubborn, false)
}

/// The first time the program is only left without its window.
pub fn show_until_asked_twice() -> Result<(), PlatformError> {
    show(false, true)
}

fn show(is_stubborn: bool, stays: bool) -> Result<(), PlatformError> {
    let main = MainThreadMarker::new().ok_or_else(|| PlatformError::Os {
        call: "NSApplication",
        message: "not the main thread".to_owned(),
    })?;
    let app = NSApplication::sharedApplication(main);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let place = NSRect::new(NSPoint::new(FAR_AWAY, FAR_AWAY), NSSize::new(400.0, 300.0));
    // SAFETY: the window is not released when it closes: it is held here.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(main),
            place,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.orderFrontRegardless();
    let mood = Mood {
        is_stubborn,
        stays: Cell::new(stays),
    };
    let delegate = Delegate::new(main, mood);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
    Ok(())
}
