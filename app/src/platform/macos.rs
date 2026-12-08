//! On macOS a `sluice://` link reaches a running app, or the app it launches, as an Apple Event
//! (`kInternetEventClass`, `kAEGetURL`), not in `argv`. winit does not handle that event, so this
//! module installs a handler on the shared `NSAppleEventManager` before the event loop starts.
//!
//! This is the app's only `unsafe` code: Objective-C calls through `objc2`.

#![allow(unsafe_code)]

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{ClassType, define_class, msg_send, sel};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager};

/// `'GURL'`, both the event class and the event id of an "open this URL" event.
const GET_URL: u32 = u32::from_be_bytes(*b"GURL");
/// `'----'`, the keyword of the event's direct object: the URL.
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

/// What the app does with a link the system hands it.
type Opened = Box<dyn Fn(String)>;

thread_local! {
    static OPENED: RefCell<Option<Opened>> = const { RefCell::new(None) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "SluiceLinkHandler"]
    struct LinkHandler;

    unsafe impl NSObjectProtocol for LinkHandler {}

    impl LinkHandler {
        #[unsafe(method(handleGetURL:withReplyEvent:))]
        fn handle_get_url(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            let url = event
                .paramDescriptorForKeyword(DIRECT_OBJECT)
                .and_then(|descriptor| descriptor.stringValue())
                .map(|text| text.to_string());
            if let Some(url) = url {
                OPENED.with(|opened| {
                    if let Some(opened) = opened.borrow().as_ref() {
                        opened(url);
                    }
                });
            }
        }
    }
);

/// Calls `opened` on the main thread with each link the system hands the app.
pub fn listen(opened: impl Fn(String) + 'static) {
    OPENED.with(|slot| *slot.borrow_mut() = Some(Box::new(opened)));
    let handler: Retained<LinkHandler> = unsafe { msg_send![LinkHandler::class(), new] };
    unsafe {
        NSAppleEventManager::sharedAppleEventManager()
            .setEventHandler_andSelector_forEventClass_andEventID(
                &handler,
                sel!(handleGetURL:withReplyEvent:),
                GET_URL,
                GET_URL,
            );
    }
    // The manager does not retain its handler, and the handler lives as long as the app.
    std::mem::forget(handler);
}
