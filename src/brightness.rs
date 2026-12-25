//! Brightness of the displays. macOS offers no public way to learn about it. Its own
//! DisplayServices framework tells about every change. Without it this indicator stays silent.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::{CStr, c_void};

use dispatch2::DispatchQueue;
use objc2_core_graphics::CGGetActiveDisplayList;

use crate::activity::Activity;
use crate::app::{app, now};
use crate::settings::{self, Flag};

const FRAMEWORK: &CStr =
    c"/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices";
/// macOS adjusts a display to the light in the room in small steps, and a key press moves it by a
/// sixteenth. With the adjustment on, only a change of this size within the time below counts.
const STEP: f64 = 0.05;
const STEP_SECONDS: f64 = 0.3;

type Read = unsafe extern "C" fn(u32, *mut f32) -> i32;
type IsAdjusted = unsafe extern "C" fn(u32, *mut bool) -> i32;
type CanChange = unsafe extern "C" fn(u32) -> bool;
type Changed = extern "C" fn(*mut c_void, *mut c_void, *const c_void, *const c_void, *const c_void);
type Listen = unsafe extern "C" fn(u32, *mut c_void, Changed) -> i32;

struct Services {
    read: Read,
    is_adjusted: IsAdjusted,
    can_change: CanChange,
    listen: Listen,
}

impl Services {
    fn load() -> Option<Services> {
        // SAFETY: the types match what the functions of this framework take, tried on macOS 27.3.
        unsafe {
            let library = libc::dlopen(FRAMEWORK.as_ptr(), libc::RTLD_LAZY);
            if library.is_null() {
                return None;
            }
            let find = |name: &CStr| {
                let found = libc::dlsym(library, name.as_ptr());
                (!found.is_null()).then_some(found)
            };
            Some(Services {
                read: std::mem::transmute::<*mut c_void, Read>(find(
                    c"DisplayServicesGetBrightness",
                )?),
                is_adjusted: std::mem::transmute::<*mut c_void, IsAdjusted>(find(
                    c"DisplayServicesAmbientLightCompensationEnabled",
                )?),
                can_change: std::mem::transmute::<*mut c_void, CanChange>(find(
                    c"DisplayServicesCanChangeBrightness",
                )?),
                listen: std::mem::transmute::<*mut c_void, Listen>(find(
                    c"DisplayServicesRegisterForBrightnessChangeNotifications",
                )?),
            })
        }
    }

    fn brightness(&self, display: u32) -> Option<f64> {
        let mut value = 0.0;
        let result = unsafe { (self.read)(display, &mut value) };
        (result == 0).then(|| f64::from(value).clamp(0.0, 1.0))
    }

    /// Whether macOS follows the light in the room.
    fn is_adjusted(&self, display: u32) -> bool {
        let mut on = false;
        unsafe { (self.is_adjusted)(display, &mut on) };
        on
    }
}

/// Called on a thread of the framework. The observer is the number of the display.
extern "C" fn changed(
    _center: *mut c_void,
    observer: *mut c_void,
    _name: *const c_void,
    _object: *const c_void,
    _info: *const c_void,
) {
    let display = observer as usize as u32;
    DispatchQueue::main().exec_async(move || app().brightness.changed(display));
}

struct Level {
    value: f64,
    /// Where the current run of changes began, and when.
    from: f64,
    since: f64,
}

impl Level {
    fn new(value: f64) -> Level {
        Level {
            value,
            from: value,
            since: 0.0,
        }
    }

    /// Takes in a new value and returns whether a person changed it, as far as one can tell.
    fn update(&mut self, value: f64, now: f64, is_adjusted: bool) -> bool {
        if value == self.value {
            return false;
        }
        if now - self.since > STEP_SECONDS {
            self.from = self.value;
            self.since = now;
        }
        self.value = value;
        !is_adjusted || (value - self.from).abs() >= STEP
    }
}

#[derive(Default)]
pub struct Brightness {
    services: OnceCell<Option<Services>>,
    /// The displays that are listened to.
    displays: RefCell<HashMap<u32, Level>>,
}

impl Brightness {
    fn services(&self) -> Option<&Services> {
        self.services.get_or_init(Services::load).as_ref()
    }

    /// Listens to every display whose brightness macOS can change. Also called when displays come
    /// and go.
    pub fn watch(&self) {
        let Some(services) = self.services() else {
            return;
        };
        let present = active_displays();
        let mut displays = self.displays.borrow_mut();
        displays.retain(|display, _| present.contains(display));
        for display in present {
            if displays.contains_key(&display) || !unsafe { (services.can_change)(display) } {
                continue;
            }
            if let Some(value) = services.brightness(display) {
                unsafe { (services.listen)(display, display as usize as *mut c_void, changed) };
                displays.insert(display, Level::new(value));
            }
        }
    }

    fn changed(&self, display: u32) {
        let Some(services) = self.services() else {
            return;
        };
        let Some(value) = services.brightness(display) else {
            return;
        };
        let is_adjusted = services.is_adjusted(display);
        let by_person = self
            .displays
            .borrow_mut()
            .get_mut(&display)
            .is_some_and(|level| level.update(value, now(), is_adjusted));
        if by_person && settings::get(Flag::BrightnessActivity) {
            let label = format!("{}%", (value * 100.0).round());
            let activity = Activity::gauge("sun.max.fill", label, value);
            app().activities.flash(activity, 1.6);
        }
    }
}

fn active_displays() -> Vec<u32> {
    let mut displays = [0; 16];
    let mut count = 0;
    // SAFETY: the function writes at most as many numbers as it is told there is room for.
    unsafe { CGGetActiveDisplayList(displays.len() as u32, displays.as_mut_ptr(), &mut count) };
    displays[..displays.len().min(count as usize)].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_key_press_from_the_light_in_the_room() {
        // Nothing else changes the display while the adjustment is off.
        let mut level = Level::new(0.5);
        assert!(level.update(0.51, 10.0, false));
        assert!(!level.update(0.51, 10.1, false));

        let mut level = Level::new(0.5);
        for step in 1..=60 {
            let t = f64::from(step) / 20.0;
            assert!(!level.update(0.5 + t * 0.1, t, true), "after {t} s");
        }
        // A key press arrives at once or as a short run of steps.
        assert!(level.update(level.value + 0.0625, 20.0, true));
        let from = level.value;
        assert!(!level.update(from + 0.03, 30.0, true));
        assert!(level.update(from + 0.06, 30.1, true));
    }
}
