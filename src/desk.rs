//! What the app needs from the rest of the Mac: the pointer, the keyboard, the clipboard and the app
//! in front. "lite-notch check" puts stand-ins here, so that it runs while someone uses the Mac.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSEvent, NSPasteboard,
    NSPasteboardAccessBehavior, NSRunningApplication, NSWindow,
};
use objc2_foundation::{NSPoint, NSRect};

use crate::objc::Panel;
use crate::presence;

/// Where the pointer is, in global coordinates.
pub fn pointer() -> NSPoint {
    #[cfg(feature = "dev")]
    if let Some(p) = stand_in::pointer() {
        return p;
    }
    NSEvent::mouseLocation()
}

pub fn pasteboard() -> Retained<NSPasteboard> {
    #[cfg(feature = "dev")]
    if let Some(pb) = stand_in::pasteboard() {
        return pb;
    }
    NSPasteboard::generalPasteboard()
}

/// True when the system lets this app read what other apps copy without asking each time.
pub fn may_read_pasteboard() -> bool {
    #[cfg(feature = "dev")]
    if stand_in::is_on() {
        return true;
    }
    NSPasteboard::generalPasteboard().accessBehavior() == NSPasteboardAccessBehavior::AlwaysAllow
}

pub fn has_keyboard(panel: &Panel) -> bool {
    #[cfg(feature = "dev")]
    if stand_in::is_on() {
        return stand_in::has_keyboard(panel);
    }
    panel.isKeyWindow()
}

/// Shows the panel and gives it the keyboard.
pub fn take_keyboard(panel: &Panel) {
    #[cfg(feature = "dev")]
    if stand_in::is_on() {
        return stand_in::take_keyboard(panel);
    }
    panel.makeKeyAndOrderFront(None);
}

pub fn show(panel: &Panel) {
    #[cfg(feature = "dev")]
    if stand_in::is_on() {
        return;
    }
    panel.orderFrontRegardless();
}

/// Takes the panel off the screen, and with it the keyboard.
pub fn hide(panel: &Panel) {
    #[cfg(feature = "dev")]
    if stand_in::is_on() {
        return stand_in::hide(panel);
    }
    panel.orderOut(None);
}

/// Brings this app and one of its windows to the front.
pub fn come_to_front(mtm: MainThreadMarker, window: Option<&NSWindow>) {
    #[cfg(feature = "dev")]
    if stand_in::is_on() {
        return stand_in::set_front(std::process::id() as i32);
    }
    #[allow(deprecated)]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    if let Some(window) = window {
        window.makeKeyAndOrderFront(None);
    }
}

/// Whether this app is the one in front.
pub fn is_in_front(mtm: MainThreadMarker) -> bool {
    #[cfg(feature = "dev")]
    if stand_in::is_on() {
        return stand_in::front() == std::process::id() as i32;
    }
    NSApplication::sharedApplication(mtm).isActive()
}

/// Brings another app to the front.
pub fn bring_to_front(process: i32) {
    #[cfg(feature = "dev")]
    if stand_in::is_on() {
        return stand_in::set_front(process);
    }
    if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(process) {
        app.activateWithOptions(NSApplicationActivationOptions::empty());
    }
}

/// For each display, whether an app is full screen on it.
pub fn full_screen(displays: &[NSRect]) -> Vec<bool> {
    #[cfg(feature = "dev")]
    if stand_in::is_on() {
        return vec![false; displays.len()];
    }
    presence::full_screen(displays)
}

/// Follows what AppKit does with the keyboard, without a window on screen.
#[cfg(feature = "dev")]
pub mod stand_in {
    use std::cell::Cell;

    use objc2::rc::Retained;
    use objc2_app_kit::{NSPasteboard, NSWindowDidResignKeyNotification};
    use objc2_foundation::{NSNotificationCenter, NSPoint};

    use crate::app::app;
    use crate::objc::{Panel, ns};

    thread_local! {
        static ON: Cell<bool> = const { Cell::new(false) };
        static POINTER: Cell<NSPoint> = const { Cell::new(NSPoint::new(0.0, 0.0)) };
        /// The panel with the keyboard. Only compared, never followed.
        static KEYBOARD: Cell<*const Panel> = const { Cell::new(std::ptr::null()) };
        static FRONT: Cell<i32> = const { Cell::new(0) };
    }

    pub fn turn_on() {
        ON.set(true);
    }

    pub fn is_on() -> bool {
        ON.get()
    }

    pub fn pointer() -> Option<NSPoint> {
        is_on().then(|| POINTER.get())
    }

    pub fn set_pointer(p: NSPoint) {
        POINTER.set(p);
    }

    pub fn pasteboard() -> Option<Retained<NSPasteboard>> {
        let name = format!("lite-notch-check-{}", std::process::id());
        is_on().then(|| NSPasteboard::pasteboardWithName(&ns(&name)))
    }

    pub fn has_keyboard(panel: &Panel) -> bool {
        std::ptr::eq(KEYBOARD.get(), panel)
    }

    pub fn take_keyboard(panel: &Panel) {
        if app().takes_keys(panel) {
            KEYBOARD.set(panel);
        }
    }

    pub fn hide(panel: &Panel) {
        if has_keyboard(panel) {
            lose_keyboard(panel);
        }
    }

    /// The keyboard goes to another window, as when someone clicks there.
    pub fn lose_keyboard(panel: &Panel) {
        KEYBOARD.set(std::ptr::null());
        unsafe {
            NSNotificationCenter::defaultCenter()
                .postNotificationName_object(NSWindowDidResignKeyNotification, Some(panel));
        }
    }

    pub fn front() -> i32 {
        FRONT.get()
    }

    pub fn set_front(process: i32) {
        FRONT.set(process);
        app().presence.came_to_front(process);
    }
}
