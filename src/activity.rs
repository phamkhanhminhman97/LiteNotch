//! What the closed notch shows on its sides: a brief message or a standing indicator.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
use objc2_foundation::NSTimer;

use crate::app::{app, now};
use crate::draw::{Rgba, Text, Weight};
use crate::objc::after;
use crate::settings::{self, Flag};

pub const GREEN: Rgba = Rgba(0.2, 0.84, 0.42, 1.0);
pub const ORANGE: Rgba = Rgba(1.0, 0.62, 0.04, 1.0);
pub const RED: Rgba = Rgba(1.0, 0.27, 0.23, 1.0);
pub const LABEL: Text = Text::new(11.5, Rgba::white(0.92))
    .weight(Weight::Semibold)
    .tabular();
/// How much longer an alert stays when it could not be seen.
const UNSEEN_SECONDS: f64 = 3.0;
/// News older than this is not worth showing to someone who comes back.
pub const STALE_SECONDS: f64 = 300.0;

/// Indicators that stay until they are cleared. The first one that is set shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Standing {
    AgentWaiting,
    Focus,
    AgentWorking,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Activity {
    /// SF Symbol name, drawn left of the notch.
    pub icon: &'static str,
    pub tint: Rgba,
    /// Short text drawn right of the notch. May be empty.
    pub label: String,
    /// Draws a bar filled to this share, from 0 to 1, in front of the label.
    pub level: Option<f64>,
}

impl Activity {
    pub fn new(icon: &'static str, tint: Rgba, label: impl Into<String>) -> Activity {
        Activity {
            icon,
            tint,
            label: label.into(),
            level: None,
        }
    }

    /// Something that goes from none to full, such as the volume.
    pub fn gauge(icon: &'static str, label: impl Into<String>, level: f64) -> Activity {
        Activity {
            level: Some(level),
            ..Activity::new(icon, Rgba::WHITE, label)
        }
    }
}

#[derive(Default)]
pub struct Activities {
    standing: RefCell<[Option<Activity>; 3]>,
    brief: RefCell<Option<Activity>>,
    /// The brief activity must be seen, so a passing one does not replace it.
    alerting: Cell<bool>,
    shown_at: Cell<f64>,
    timer: RefCell<Option<Retained<NSTimer>>>,
}

impl Activities {
    /// The brief activity while one is showing, otherwise the standing one.
    pub fn current(&self) -> Option<Activity> {
        self.brief
            .borrow()
            .clone()
            .or_else(|| self.standing.borrow().iter().flatten().next().cloned())
    }

    /// Shows a passing activity for a few seconds, unless an alert is showing.
    pub fn flash(&self, activity: Activity, seconds: f64) {
        if !self.alerting.get() {
            self.show(activity, seconds);
        }
    }

    /// Shows something the person should not miss, replacing any other brief activity.
    pub fn alert(&self, activity: Activity, seconds: f64) {
        self.alerting.set(true);
        self.show(activity, seconds);
    }

    fn show(&self, activity: Activity, seconds: f64) {
        *self.brief.borrow_mut() = Some(activity);
        self.shown_at.set(now());
        self.expire_in(seconds);
        app().activity_changed();
    }

    fn expire_in(&self, seconds: f64) {
        let timer = after(seconds, || app().activities.expire());
        if let Some(old) = self.timer.borrow_mut().replace(timer) {
            old.invalidate();
        }
    }

    fn expire(&self) {
        // Nobody looks at a locked Mac, so an alert waits for someone_is_back.
        if self.alerting.get() && app().is_away() {
            return;
        }
        // An open panel covers the closed notch.
        if self.alerting.get() && app().is_panel_open() {
            self.expire_in(UNSEEN_SECONDS);
            return;
        }
        *self.brief.borrow_mut() = None;
        self.alerting.set(false);
        app().activity_changed();
    }

    /// Someone is at the Mac again and gets to see an alert from the meantime.
    pub fn someone_is_back(&self) {
        if self.alerting.get() {
            let stale = now() - self.shown_at.get() > STALE_SECONDS;
            self.expire_in(if stale { 0.0 } else { UNSEEN_SECONDS });
        }
    }

    /// Sets or clears one of the indicators that stay.
    pub fn set_standing(&self, slot: Standing, activity: Option<Activity>) {
        if self.standing.borrow()[slot as usize] == activity {
            return;
        }
        self.standing.borrow_mut()[slot as usize] = activity;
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
    use super::*;

    #[test]
    fn an_agent_that_waits_comes_before_the_timer() {
        let activities = Activities::default();
        let set = |slot: Standing, label: &str| {
            activities.standing.borrow_mut()[slot as usize] =
                Some(Activity::new("timer", Rgba::WHITE, label));
        };
        let label = || activities.current().map(|a| a.label);
        assert_eq!(label(), None);
        set(Standing::AgentWorking, "working");
        assert_eq!(label().as_deref(), Some("working"));
        set(Standing::Focus, "25m");
        assert_eq!(label().as_deref(), Some("25m"));
        set(Standing::AgentWaiting, "waiting");
        assert_eq!(label().as_deref(), Some("waiting"));
    }

    #[test]
    fn shortens_long_labels() {
        assert_eq!(short("lite-notch", 16), "lite-notch");
        assert_eq!(short("minhman-workspace", 10), "minhman-w\u{2026}");
        assert_eq!(short("Đà Nẵng về đêm", 8), "Đà Nẵng\u{2026}");
    }
}
