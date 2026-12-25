//! Preferences stored in NSUserDefaults.

use std::ops::RangeInclusive;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSMutableDictionary, NSNumber, NSString, NSUserDefaults};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flag {
    Paused,
    PasteOnClick,
    HoverOpen,
    AllDisplays,
    CapsLock,
    Battery,
    CopyFeedback,
    AgentActivity,
    LimitActivity,
    MusicActivity,
    FocusActivity,
    VolumeActivity,
    OutputActivity,
    BrightnessActivity,
    FocusSound,
    HideInFullScreen,
}

impl Flag {
    fn key(self) -> &'static str {
        match self {
            Flag::Paused => "paused",
            Flag::PasteOnClick => "pasteOnClick",
            Flag::HoverOpen => "hoverOpen",
            Flag::AllDisplays => "allDisplays",
            Flag::CapsLock => "activity.capsLock",
            Flag::Battery => "activity.battery",
            Flag::CopyFeedback => "activity.copy",
            Flag::AgentActivity => "activity.agents",
            Flag::LimitActivity => "activity.limits",
            Flag::MusicActivity => "activity.music",
            Flag::FocusActivity => "activity.focus",
            Flag::VolumeActivity => "activity.volume",
            Flag::OutputActivity => "activity.output",
            Flag::BrightnessActivity => "activity.brightness",
            Flag::FocusSound => "focus.sound",
            Flag::HideInFullScreen => "hideInFullScreen",
        }
    }

    fn default(self) -> bool {
        self != Flag::Paused
    }

    const ALL: [Flag; 16] = [
        Flag::Paused,
        Flag::PasteOnClick,
        Flag::HoverOpen,
        Flag::AllDisplays,
        Flag::CapsLock,
        Flag::Battery,
        Flag::CopyFeedback,
        Flag::AgentActivity,
        Flag::LimitActivity,
        Flag::MusicActivity,
        Flag::FocusActivity,
        Flag::VolumeActivity,
        Flag::OutputActivity,
        Flag::BrightnessActivity,
        Flag::FocusSound,
        Flag::HideInFullScreen,
    ];
}

const MAX_ITEMS: &str = "history.maxItems";
const RETENTION_DAYS: &str = "history.retentionDays";
const HOTKEY_CODE: &str = "hotkey.keyCode";
const HOTKEY_MODIFIERS: &str = "hotkey.modifiers";
const FOCUS_MINUTES: &str = "focus.minutes";
const FOCUS_STATE: &str = "focus.state";
const DEVELOPER: &str = "developer";
/// The V key with Command and Shift, in Carbon terms.
pub const DEFAULT_HOTKEY: (u32, u32) = (9, 256 + 512);

fn defaults() -> Retained<NSUserDefaults> {
    NSUserDefaults::standardUserDefaults()
}

pub fn register() {
    let dict = NSMutableDictionary::<NSString, AnyObject>::new();
    for flag in Flag::ALL {
        dict.insert(
            &*NSString::from_str(flag.key()),
            &*NSNumber::new_bool(flag.default()) as &AnyObject,
        );
    }
    dict.insert(
        &*NSString::from_str(MAX_ITEMS),
        &*NSNumber::new_isize(500) as &AnyObject,
    );
    dict.insert(
        &*NSString::from_str(RETENTION_DAYS),
        &*NSNumber::new_isize(30) as &AnyObject,
    );
    dict.insert(
        &*NSString::from_str(HOTKEY_CODE),
        &*NSNumber::new_isize(DEFAULT_HOTKEY.0 as isize) as &AnyObject,
    );
    dict.insert(
        &*NSString::from_str(HOTKEY_MODIFIERS),
        &*NSNumber::new_isize(DEFAULT_HOTKEY.1 as isize) as &AnyObject,
    );
    dict.insert(
        &*NSString::from_str(FOCUS_MINUTES),
        &*NSNumber::new_isize(25) as &AnyObject,
    );
    unsafe { defaults().registerDefaults(&dict) };
}

pub fn get(flag: Flag) -> bool {
    defaults().boolForKey(&NSString::from_str(flag.key()))
}

pub fn set(flag: Flag, value: bool) {
    defaults().setBool_forKey(value, &NSString::from_str(flag.key()));
}

/// Whether "lite-notch ctl" may write files and press keys. A test instance with a folder of its
/// own always takes these commands.
pub fn takes_developer_commands() -> bool {
    std::env::var_os("LITENOTCH_DIR").is_some()
        || defaults().boolForKey(&NSString::from_str(DEVELOPER))
}

/// A number in the given range. Zero stands for the upper end, because someone who sets it wants no
/// limit.
fn limit(key: &str, range: RangeInclusive<isize>) -> isize {
    match defaults().integerForKey(&NSString::from_str(key)) {
        0 => *range.end(),
        n => n.clamp(*range.start(), *range.end()),
    }
}

pub fn max_items() -> usize {
    limit(MAX_ITEMS, 20..=5000) as usize
}

pub fn retention_days() -> f64 {
    limit(RETENTION_DAYS, 1..=3650) as f64
}

pub fn hotkey_code() -> u32 {
    defaults()
        .integerForKey(&NSString::from_str(HOTKEY_CODE))
        .clamp(0, 127) as u32
}

pub fn hotkey_modifiers() -> u32 {
    defaults()
        .integerForKey(&NSString::from_str(HOTKEY_MODIFIERS))
        .clamp(0, 0xffff) as u32
}

/// Length of a focus session.
pub fn focus_minutes() -> u32 {
    defaults()
        .integerForKey(&NSString::from_str(FOCUS_MINUTES))
        .clamp(5, 120) as u32
}

pub fn set_focus_minutes(minutes: u32) {
    defaults().setInteger_forKey(minutes as isize, &NSString::from_str(FOCUS_MINUTES));
}

/// The focus timer as it was last saved, or an empty string.
pub fn focus_state() -> String {
    defaults()
        .stringForKey(&NSString::from_str(FOCUS_STATE))
        .map(|s| s.to_string())
        .unwrap_or_default()
}

pub fn set_focus_state(state: &str) {
    let state = NSString::from_str(state);
    unsafe {
        defaults().setObject_forKey(Some(&state), &NSString::from_str(FOCUS_STATE));
    }
}
