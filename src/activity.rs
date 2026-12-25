//! What the closed notch shows on its sides: a brief message or a standing indicator.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
use objc2_foundation::NSTimer;

use crate::app::app;
use crate::draw::{Rgba, Text, Weight};
use crate::objc::after;
use crate::settings::{self, Flag};

pub const GREEN: Rgba = Rgba(0.2, 0.84, 0.42, 1.0);
pub const ORANGE: Rgba = Rgba(1.0, 0.62, 0.04, 1.0);
pub const RED: Rgba = Rgba(1.0, 0.27, 0.23, 1.0);
pub const LABEL: Text = Text::new(11.5, Rgba::white(0.92)).weight(Weight::Semibold);

#[derive(Clone, PartialEq, Debug)]
pub struct Activity {
    /// SF Symbol name, drawn left of the notch.
    pub icon: &'static str,
    pub tint: Rgba,
    /// Short text drawn right of the notch. May be empty.
    pub label: String,
}

impl Activity {
    pub fn new(icon: &'static str, tint: Rgba, label: impl Into<String>) -> Activity {
        Activity {
            icon,
            tint,
            label: label.into(),
        }
    }
}

#[derive(Default)]
pub struct Activities {
    standing: RefCell<Option<Activity>>,
    brief: RefCell<Option<Activity>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
}

impl Activities {
    /// The brief activity while one is showing, otherwise the standing one.
    pub fn current(&self) -> Option<Activity> {
        self.brief
            .borrow()
            .clone()
            .or_else(|| self.standing.borrow().clone())
    }

    /// Shows an activity for a few seconds, replacing any other brief one.
    pub fn flash(&self, activity: Activity, seconds: f64) {
        *self.brief.borrow_mut() = Some(activity);
        let timer = after(seconds, || {
            let activities = &app().activities;
            *activities.brief.borrow_mut() = None;
            app().activity_changed();
        });
        if let Some(old) = self.timer.borrow_mut().replace(timer) {
            old.invalidate();
        }
        app().activity_changed();
    }

    /// Sets the indicator that stays until it is replaced or cleared.
    pub fn set_standing(&self, activity: Option<Activity>) {
        if *self.standing.borrow() == activity {
            return;
        }
        *self.standing.borrow_mut() = activity;
        app().activity_changed();
    }
}

/// Cuts a label so the closed notch stays compact.
pub fn short(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

/// Flashes ON or OFF when Caps Lock changes.
pub fn watch_caps_lock() {
    let caps = |flags: NSEventModifierFlags| flags.contains(NSEventModifierFlags::CapsLock);
    let last = Cell::new(caps(NSEvent::modifierFlags_class()));
    let block = RcBlock::new(move |event: NonNull<NSEvent>| {
        let on = caps(unsafe { event.as_ref() }.modifierFlags());
        if on != last.replace(on) && settings::get(Flag::CapsLock) {
            let (icon, label) = if on {
                ("capslock.fill", "ON")
            } else {
                ("capslock", "OFF")
            };
            app()
                .activities
                .flash(Activity::new(icon, Rgba::WHITE, label), 1.6);
        }
    });
    let monitor =
        NSEvent::addGlobalMonitorForEventsMatchingMask_handler(NSEventMask::FlagsChanged, &block);
    // The monitor lasts for the life of the process.
    std::mem::forget(monitor);
}

#[cfg(test)]
mod tests {
    use super::short;

    #[test]
    fn shortens_long_labels() {
        assert_eq!(short("lite-notch", 16), "lite-notch");
        assert_eq!(short("minhman-workspace", 10), "minhman-w\u{2026}");
        assert_eq!(short("Đà Nẵng về đêm", 8), "Đà Nẵng\u{2026}");
    }
}
