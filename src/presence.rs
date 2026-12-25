//! Whether anyone can see the notch. Timers rest while the displays are off, the Mac is locked or
//! another user is logged in, and a drawn notch steps aside for an app that goes full screen.

use std::cell::Cell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSRunningApplication, NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification,
    NSWorkspaceApplicationKey, NSWorkspaceDidActivateApplicationNotification,
    NSWorkspaceScreensDidSleepNotification, NSWorkspaceScreensDidWakeNotification,
    NSWorkspaceSessionDidBecomeActiveNotification, NSWorkspaceSessionDidResignActiveNotification,
};
use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption};
use objc2_foundation::{
    NSArray, NSDictionary, NSNotification, NSNotificationCenter, NSNumber, NSOperationQueue,
    NSProcessInfo, NSProcessInfoPowerStateDidChangeNotification, NSRect, NSString,
};

use crate::app::app;
use crate::desk;
use crate::draw::rect;
use crate::objc::{after, ns, on_distributed};

/// Window layers in the system's window list.
const NORMAL_LAYER: i64 = 0;
const MENU_BAR_LAYER: i64 = 24;
/// Share of a display that a window has to cover to count as full screen.
const COVER: f64 = 0.9;
/// A window is still sliding into its Space when the change is announced, so it is checked again.
const SETTLE_SECONDS: f64 = 0.6;

#[derive(Default)]
pub struct Presence {
    asleep: Cell<bool>,
    locked: Cell<bool>,
    /// Another user is at the Mac.
    switched: Cell<bool>,
    /// Process of the app that was in front last, other than this one.
    last_app: Cell<i32>,
}

impl Presence {
    pub fn is_away(&self) -> bool {
        self.asleep.get() || self.locked.get() || self.switched.get()
    }

    /// Low Power Mode is on, so what can wait looks less often.
    pub fn saves_power(&self) -> bool {
        NSProcessInfo::processInfo().isLowPowerModeEnabled()
    }

    fn set(&self, flag: &Cell<bool>, value: bool) {
        let before = self.is_away();
        flag.set(value);
        if self.is_away() != before {
            app().presence_changed();
        }
    }

    /// An app came to the front.
    pub fn came_to_front(&self, process: i32) {
        if process != std::process::id() as i32 {
            self.last_app.set(process);
        }
    }

    /// A window of this app is done. The app is otherwise never in front, so the one used last gets
    /// the keyboard back, unless someone already went to another app.
    pub fn step_back(&self) {
        let app = app();
        if desk::is_in_front(app.mtm) && !app.settings_window.is_open() {
            desk::bring_to_front(self.last_app.get());
        }
    }

    pub fn pretend_locked(&self) {
        self.set(&self.locked, true);
    }

    /// Someone is using the notch, so the Mac cannot be locked. This ends the rest if macOS never
    /// told that it was unlocked.
    pub fn someone_is_here(&self) {
        for flag in [&self.asleep, &self.locked, &self.switched] {
            self.set(flag, false);
        }
    }
}

pub fn watch(mtm: MainThreadMarker) {
    let workspace = NSWorkspace::sharedWorkspace();
    if let Some(front) = workspace.frontmostApplication() {
        app().presence.came_to_front(front.processIdentifier());
    }
    let workspace = workspace.notificationCenter();
    // Every observation here lasts for the life of the process.
    let on = |name: &NSString, f: fn(&NSNotification)| {
        let block = RcBlock::new(move |note: NonNull<NSNotification>| f(unsafe { note.as_ref() }));
        std::mem::forget(unsafe {
            workspace.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
        });
    };
    unsafe {
        on(NSWorkspaceScreensDidSleepNotification, |_| {
            let presence = &app().presence;
            presence.set(&presence.asleep, true);
        });
        on(NSWorkspaceScreensDidWakeNotification, |_| {
            let presence = &app().presence;
            presence.set(&presence.asleep, false);
        });
        on(NSWorkspaceSessionDidResignActiveNotification, |_| {
            let presence = &app().presence;
            presence.set(&presence.switched, true);
        });
        on(NSWorkspaceSessionDidBecomeActiveNotification, |_| {
            let presence = &app().presence;
            presence.set(&presence.switched, false);
        });
        on(NSWorkspaceDidActivateApplicationNotification, |note| {
            let front = note
                .userInfo()
                .and_then(|info| info.objectForKey(&**NSWorkspaceApplicationKey))
                .and_then(|front| front.downcast::<NSRunningApplication>().ok());
            if let Some(front) = front {
                app().presence.came_to_front(front.processIdentifier());
            }
            app().check_full_screen();
        });
        on(NSWorkspaceActiveSpaceDidChangeNotification, |_| {
            app().check_full_screen();
            let _ = after(SETTLE_SECONDS, || app().check_full_screen());
        });
    }
    on_distributed(mtm, "com.apple.screenIsLocked", |_| {
        let presence = &app().presence;
        presence.set(&presence.locked, true);
    });
    on_distributed(mtm, "com.apple.screenIsUnlocked", |_| {
        let presence = &app().presence;
        presence.set(&presence.locked, false);
    });
    // Posted on any thread, hence the main queue.
    let power = RcBlock::new(|_: NonNull<NSNotification>| app().presence_changed());
    std::mem::forget(unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSProcessInfoPowerStateDidChangeNotification),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &power,
        )
    });
}

struct Window {
    layer: i64,
    bounds: NSRect,
}

/// The windows on screen, with the origin at the top left of the main display. Bounds and layers
/// need no permission, unlike window titles.
fn windows() -> Vec<Window> {
    let options =
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(options, 0) else {
        return Vec::new();
    };
    // SAFETY: the list is a CFArray of CFDictionary with CFString keys, which bridge to these.
    let list: &NSArray<NSDictionary<NSString, AnyObject>> =
        unsafe { &*(&*list as *const _ as *const _) };
    list.iter()
        .filter_map(|window| {
            let number = |key: &str| number(&window, key);
            if number("kCGWindowAlpha")? <= 0.0 {
                return None;
            }
            let bounds = window
                .objectForKey(&ns("kCGWindowBounds"))?
                .downcast::<NSDictionary>()
                .ok()?;
            // SAFETY: the bounds dictionary has string keys and number values.
            let bounds: Retained<NSDictionary<NSString, AnyObject>> =
                unsafe { Retained::cast_unchecked(bounds) };
            let side = |key: &str| self::number(&bounds, key);
            Some(Window {
                layer: number("kCGWindowLayer")? as i64,
                bounds: rect(side("X")?, side("Y")?, side("Width")?, side("Height")?),
            })
        })
        .collect()
}

fn number(dictionary: &NSDictionary<NSString, AnyObject>, key: &str) -> Option<f64> {
    let value = dictionary.objectForKey(&ns(key))?;
    Some(value.downcast::<NSNumber>().ok()?.as_f64())
}

/// Share of the display that the window covers.
fn share(window: NSRect, display: NSRect) -> f64 {
    let overlap =
        |a: f64, a_len: f64, b: f64, b_len: f64| ((a + a_len).min(b + b_len) - a.max(b)).max(0.0);
    let w = overlap(
        window.origin.x,
        window.size.width,
        display.origin.x,
        display.size.width,
    );
    let h = overlap(
        window.origin.y,
        window.size.height,
        display.origin.y,
        display.size.height,
    );
    w * h / (display.size.width * display.size.height).max(1.0)
}

// A full-screen Space shows no menu bar, and one window covers nearly all of the display.
fn is_covered(windows: &[Window], display: NSRect) -> bool {
    let on_display = |layer: i64| {
        windows
            .iter()
            .filter(move |w| w.layer == layer)
            .map(|w| share(w.bounds, display))
    };
    !on_display(MENU_BAR_LAYER).any(|share| share > 0.0)
        && on_display(NORMAL_LAYER).any(|share| share >= COVER)
}

/// For each display, whether an app is full screen on it. Frames are in AppKit coordinates and
/// the first one is the main display.
pub fn full_screen(displays: &[NSRect]) -> Vec<bool> {
    let Some(main) = displays.first() else {
        return Vec::new();
    };
    let windows = windows();
    displays
        .iter()
        .map(|d| {
            // AppKit counts y upwards from the bottom of the main display.
            let top = main.size.height - d.origin.y - d.size.height;
            is_covered(&windows, rect(d.origin.x, top, d.size.width, d.size.height))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISPLAY: (f64, f64, f64, f64) = (-1920.0, 0.0, 1920.0, 1080.0);

    fn covered(windows: &[(i64, f64, f64, f64, f64)]) -> bool {
        let windows: Vec<Window> = windows
            .iter()
            .map(|&(layer, x, y, w, h)| Window {
                layer,
                bounds: rect(x, y, w, h),
            })
            .collect();
        is_covered(&windows, rect(DISPLAY.0, DISPLAY.1, DISPLAY.2, DISPLAY.3))
    }

    #[test]
    fn a_full_screen_window_hides_the_menu_bar() {
        // The menu bar of the other display does not count.
        assert!(covered(&[
            (24, 0.0, 0.0, 2056.0, 39.0),
            (0, -1920.0, 0.0, 1920.0, 1080.0),
        ]));
    }

    #[test]
    fn a_maximised_window_under_the_menu_bar_is_not_full_screen() {
        assert!(!covered(&[
            (24, -1920.0, 0.0, 1920.0, 24.0),
            (0, -1920.0, 24.0, 1920.0, 1056.0),
        ]));
    }

    #[test]
    fn small_windows_and_overlays_do_not_count() {
        assert!(!covered(&[(0, -1900.0, 100.0, 900.0, 700.0)]));
        assert!(!covered(&[(20, -1920.0, 0.0, 1920.0, 1080.0)]));
        assert!(!covered(&[]));
    }
}
