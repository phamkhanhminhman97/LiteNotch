//! Battery and charger changes, delivered by the system without polling.

use std::cell::Cell;
use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};

use crate::activity::{Activity, GREEN, RED};
use crate::app::app;
use crate::draw::Rgba;
use crate::objc::ns;
use crate::settings::{self, Flag};

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> *mut AnyObject;
    fn IOPSCopyPowerSourcesList(blob: *mut AnyObject) -> *mut NSArray<AnyObject>;
    fn IOPSGetPowerSourceDescription(
        blob: *mut AnyObject,
        source: *const AnyObject,
    ) -> *const NSDictionary<NSString, AnyObject>;
    fn IOPSNotificationCreateRunLoopSource(
        callback: extern "C" fn(*mut c_void),
        context: *mut c_void,
    ) -> *mut c_void;
}

unsafe extern "C" {
    fn CFRunLoopGetMain() -> *mut c_void;
    fn CFRunLoopAddSource(run_loop: *mut c_void, source: *mut c_void, mode: *const c_void);
    static kCFRunLoopCommonModes: *const c_void;
}

/// Battery levels that are announced when the charge falls to them.
const LOW_LEVELS: [i64; 3] = [20, 10, 5];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Battery {
    pub percent: i64,
    pub on_ac: bool,
    pub charged: bool,
}

/// State of the internal battery. None on a Mac without one.
pub fn read() -> Option<Battery> {
    unsafe {
        let blob = Retained::from_raw(IOPSCopyPowerSourcesInfo())?;
        let blob_ptr = Retained::as_ptr(&blob) as *mut AnyObject;
        let list = Retained::from_raw(IOPSCopyPowerSourcesList(blob_ptr))?;
        for source in list.iter() {
            let Some(description) = IOPSGetPowerSourceDescription(blob_ptr, &*source).as_ref()
            else {
                continue;
            };
            let get = |key: &str| description.objectForKey(&ns(key));
            let string = |key: &str| {
                get(key)
                    .and_then(|o| o.downcast::<NSString>().ok())
                    .map(|s| s.to_string())
            };
            let number = |key: &str| {
                get(key)
                    .and_then(|o| o.downcast::<NSNumber>().ok())
                    .map(|n| n.as_i64())
            };
            if string("Type").as_deref() != Some("InternalBattery") {
                continue;
            }
            let (current, max) = (
                number("Current Capacity")?,
                number("Max Capacity").unwrap_or(100).max(1),
            );
            return Some(Battery {
                percent: (current * 100 + max / 2) / max,
                on_ac: string("Power Source State").as_deref() == Some("AC Power"),
                charged: number("Is Charged") == Some(1),
            });
        }
        None
    }
}

/// The activity to show for a change from one battery state to the next, if it is worth showing.
pub fn announce(before: Battery, now: Battery) -> Option<Activity> {
    let percent = format!("{}%", now.percent);
    if now.on_ac != before.on_ac {
        return Some(if now.on_ac {
            Activity::new("bolt.fill", GREEN, percent)
        } else {
            Activity::new(level_icon(now.percent), Rgba::WHITE, percent)
        });
    }
    if now.on_ac {
        return (now.charged && !before.charged)
            .then(|| Activity::new("battery.100percent", GREEN, "Full"));
    }
    LOW_LEVELS
        .iter()
        .any(|level| now.percent <= *level && before.percent > *level)
        .then(|| Activity::new("battery.25percent", RED, percent))
}

fn level_icon(percent: i64) -> &'static str {
    match percent {
        88.. => "battery.100percent",
        63..88 => "battery.75percent",
        38..63 => "battery.50percent",
        13..38 => "battery.25percent",
        _ => "battery.0percent",
    }
}

#[derive(Default)]
pub struct Power {
    last: Cell<Option<Battery>>,
    notices: Cell<u32>,
}

extern "C" fn power_changed(_context: *mut c_void) {
    app().power.changed();
}

impl Power {
    pub fn start(&self) {
        self.last.set(read());
        unsafe {
            let source = IOPSNotificationCreateRunLoopSource(power_changed, std::ptr::null_mut());
            if !source.is_null() {
                CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
            }
        }
    }

    fn changed(&self) {
        self.notices.set(self.notices.get() + 1);
        let Some(now) = read() else { return };
        let Some(before) = self.last.replace(Some(now)) else {
            return;
        };
        if settings::get(Flag::Battery)
            && let Some(activity) = announce(before, now)
        {
            app().activities.flash(activity, 3.0);
        }
    }

    /// How many times the system reported a power change since launch.
    pub fn notices(&self) -> u32 {
        self.notices.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(percent: i64, on_ac: bool, charged: bool) -> Battery {
        Battery {
            percent,
            on_ac,
            charged,
        }
    }

    #[test]
    fn announces_plug_and_unplug() {
        let plugged = announce(battery(41, false, false), battery(41, true, false)).unwrap();
        assert_eq!((plugged.icon, plugged.label.as_str()), ("bolt.fill", "41%"));
        let unplugged = announce(battery(82, true, false), battery(82, false, false)).unwrap();
        assert_eq!(
            (unplugged.icon, unplugged.label.as_str()),
            ("battery.75percent", "82%")
        );
    }

    #[test]
    fn announces_full_once() {
        assert_eq!(
            announce(battery(99, true, false), battery(100, true, true))
                .unwrap()
                .label,
            "Full"
        );
        assert_eq!(
            announce(battery(100, true, true), battery(100, true, true)),
            None
        );
    }

    #[test]
    fn announces_low_levels_only_when_crossed() {
        assert_eq!(
            announce(battery(21, false, false), battery(20, false, false))
                .unwrap()
                .label,
            "20%"
        );
        assert_eq!(
            announce(battery(20, false, false), battery(19, false, false)),
            None
        );
        assert_eq!(
            announce(battery(11, false, false), battery(9, false, false))
                .unwrap()
                .label,
            "9%"
        );
        assert_eq!(
            announce(battery(50, false, false), battery(49, false, false)),
            None
        );
        // Charging through a level says nothing.
        assert_eq!(
            announce(battery(19, true, false), battery(21, true, false)),
            None
        );
    }
}
