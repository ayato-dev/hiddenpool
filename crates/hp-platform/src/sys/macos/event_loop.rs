//! How a program with windows ends on a Mac: when the system asks it to, and without being
//! torn off in the middle of its own code.

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{
    AllocAnyThread as _, DefinedClass as _, MainThreadMarker, define_class, msg_send, sel,
};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager, NSPoint};

/// Names of the Apple event "quit" and of what it tells about its reason.
const CORE_EVENT: u32 = u32::from_be_bytes(*b"aevt");
const QUIT: u32 = u32::from_be_bytes(*b"quit");
const REASON: u32 = u32::from_be_bytes(*b"why?");
/// The person logs out, restarts or shuts down the Mac.
const LEAVING: [u32; 4] = [
    u32::from_be_bytes(*b"quia"),
    u32::from_be_bytes(*b"rlgo"),
    u32::from_be_bytes(*b"rest"),
    u32::from_be_bytes(*b"shut"),
];

/// Who wants the program to quit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuitRequest {
    /// The person, from the Dock.
    Person,
    /// The system, which itself is about to stop.
    System,
}

type Handler = Box<dyn Fn(QuitRequest)>;

define_class!(
    // SAFETY: `NSObject` asks nothing of its subclasses, and this one does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "HiddenPoolQuitRequests"]
    #[ivars = Handler]
    struct QuitRequests;

    impl QuitRequests {
        // SAFETY: the manager of Apple events calls its handlers with exactly these arguments.
        #[unsafe(method(quit:reply:))]
        fn quit(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            (self.ivars())(who(event));
        }
    }
);

fn who(event: &NSAppleEventDescriptor) -> QuitRequest {
    let reason = event
        .attributeDescriptorForKeyword(REASON)
        .map(|reason| reason.enumCodeValue());
    if reason.is_some_and(|reason| LEAVING.contains(&reason)) {
        QuitRequest::System
    } else {
        QuitRequest::Person
    }
}

/// Calls `handler` instead of ending the program at once, as the system does by itself. Call
/// on the main thread once the event loop runs.
pub fn on_quit_request(handler: impl Fn(QuitRequest) + 'static) {
    thread_local! {
        /// The manager does not keep its handlers alive.
        static HANDLER: OnceCell<Retained<QuitRequests>> = const { OnceCell::new() };
    }
    HANDLER.with(|kept| {
        let object = kept.get_or_init(|| {
            let this = QuitRequests::alloc().set_ivars(Box::new(handler));
            // SAFETY: `init` of `NSObject` takes nothing and returns the object.
            unsafe { msg_send![super(this), init] }
        });
        let object: &AnyObject = object;
        // SAFETY: the object has this method, and it lives as long as the thread.
        unsafe {
            NSAppleEventManager::sharedAppleEventManager()
                .setEventHandler_andSelector_forEventClass_andEventID(
                    object,
                    sel!(quit:reply:),
                    CORE_EVENT,
                    QUIT,
                );
        }
    });
}

/// Makes the event loop return to whoever has started it. The usual way of a Mac program
/// ends the process right there, and nothing after the loop would run.
pub fn end() {
    let Some(main) = MainThreadMarker::new() else {
        tracing::error!("only the main thread can end the event loop");
        return;
    };
    let app = NSApplication::sharedApplication(main);
    app.stop(None);
    // The loop looks whether to stop only after an event.
    let nudge = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::ApplicationDefined,
        NSPoint::ZERO,
        NSEventModifierFlags::empty(),
        0.0,
        0,
        None,
        0,
        0,
        0,
    );
    if let Some(nudge) = nudge {
        app.postEvent_atStart(&nudge, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logging_out_is_told_from_a_quit_of_the_person() {
        let event = NSAppleEventDescriptor::appleEventWithEventClass_eventID_targetDescriptor_returnID_transactionID(
            CORE_EVENT, QUIT, None, -1, 0,
        );
        assert_eq!(who(&event), QuitRequest::Person);
        let reason = NSAppleEventDescriptor::descriptorWithEnumCode(LEAVING[1]);
        event.setAttributeDescriptor_forKeyword(&reason, REASON);
        assert_eq!(who(&event), QuitRequest::System);
    }
}
