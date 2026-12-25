//! Preferences stored in NSUserDefaults.

use std::cell::OnceCell;
use std::ops::RangeInclusive;

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSMutableDictionary, NSNumber, NSString, NSUserDefaults};

use crate::app::data_dir;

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
    Cards,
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
            Flag::Cards => "activity.cards",
            Flag::FocusSound => "focus.sound",
            Flag::HideInFullScreen => "hideInFullScreen",
        }
    }

    fn default(self) -> bool {
        self != Flag::Paused
    }

    pub const ALL: [Flag; 17] = [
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
        Flag::Cards,
        Flag::FocusSound,
        Flag::HideInFullScreen,
    ];
}

/// Settings that are a number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Number {
    /// Clipboard items that are kept.
    MaxItems,
    RetentionDays,
    /// How long the pointer rests on the notch before it opens, in milliseconds.
    HoverDelay,
    FocusMinutes,
    ShortBreakMinutes,
    LongBreakMinutes,
    /// Focus sessions before the break is a long one.
    Round,
}

impl Number {
    fn key(self) -> &'static str {
        match self {
            Number::MaxItems => "history.maxItems",
            Number::RetentionDays => "history.retentionDays",
            Number::HoverDelay => "hover.milliseconds",
            Number::FocusMinutes => "focus.minutes",
            Number::ShortBreakMinutes => "focus.shortBreak",
            Number::LongBreakMinutes => "focus.longBreak",
            Number::Round => "focus.round",
        }
    }

    fn default(self) -> isize {
        match self {
            Number::MaxItems => 500,
            Number::RetentionDays => 30,
            // Oyenza Studio went from 140 to 220 because the shorter time caught passing pointers.
            Number::HoverDelay => 220,
            Number::FocusMinutes => 25,
            Number::ShortBreakMinutes => 5,
            Number::LongBreakMinutes => 15,
            Number::Round => 4,
        }
    }

    fn range(self) -> RangeInclusive<isize> {
        match self {
            Number::MaxItems => 20..=5000,
            Number::RetentionDays => 1..=3650,
            Number::HoverDelay => 50..=2000,
            Number::FocusMinutes => 5..=120,
            Number::ShortBreakMinutes | Number::LongBreakMinutes => 1..=60,
            // The page has room for this many dots.
            Number::Round => 2..=6,
        }
    }

    const ALL: [Number; 7] = [
        Number::MaxItems,
        Number::RetentionDays,
        Number::HoverDelay,
        Number::FocusMinutes,
        Number::ShortBreakMinutes,
        Number::LongBreakMinutes,
        Number::Round,
    ];
}

const HOTKEY_CODE: &str = "hotkey.keyCode";
const HOTKEY_MODIFIERS: &str = "hotkey.modifiers";
const FOCUS_STATE: &str = "focus.state";
const DEVELOPER: &str = "developer";
/// The V key with Command and Shift, in Carbon terms.
const DEFAULT_HOTKEY: (u32, u32) = (9, 256 + 512);

/// A test instance has a data folder of its own. It also has its own settings, and takes commands
/// only from a "lite-notch ctl" that was started with the same variable.
pub fn is_test() -> bool {
    std::env::var_os("LITENOTCH_DIR").is_some()
}

/// Where a test instance keeps its settings, without the ".plist" that macOS adds.
pub fn test_domain() -> Option<String> {
    if !is_test() {
        return None;
    }
    let dir = data_dir();
    // One folder can be written in several ways, such as /tmp and /private/tmp.
    let dir = dir.canonicalize().or_else(|_| std::path::absolute(&dir));
    Some(dir.ok()?.join("settings").to_string_lossy().into_owned())
}

thread_local! {
    static DEFAULTS: OnceCell<Retained<NSUserDefaults>> = const { OnceCell::new() };
}

fn defaults() -> Retained<NSUserDefaults> {
    DEFAULTS.with(|cell| {
        cell.get_or_init(|| {
            test_domain()
                .and_then(|name| {
                    let name = NSString::from_str(&name);
                    NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(&name))
                })
                .unwrap_or_else(NSUserDefaults::standardUserDefaults)
        })
        .clone()
    })
}

pub fn register() {
    let dict = NSMutableDictionary::<NSString, AnyObject>::new();
    let number = |key: &str, value: isize| {
        dict.insert(
            &*NSString::from_str(key),
            &*NSNumber::new_isize(value) as &AnyObject,
        );
    };
    for n in Number::ALL {
        number(n.key(), n.default());
    }
    number(HOTKEY_CODE, DEFAULT_HOTKEY.0 as isize);
    number(HOTKEY_MODIFIERS, DEFAULT_HOTKEY.1 as isize);
    for flag in Flag::ALL {
        dict.insert(
            &*NSString::from_str(flag.key()),
            &*NSNumber::new_bool(flag.default()) as &AnyObject,
        );
    }
    unsafe { defaults().registerDefaults(&dict) };
}

pub fn get(flag: Flag) -> bool {
    defaults().boolForKey(&NSString::from_str(flag.key()))
}

pub fn set(flag: Flag, value: bool) {
    defaults().setBool_forKey(value, &NSString::from_str(flag.key()));
}

/// Whether "lite-notch ctl" may write files and press keys. A test instance always takes these
/// commands.
pub fn takes_developer_commands() -> bool {
    is_test() || defaults().boolForKey(&NSString::from_str(DEVELOPER))
}

pub fn number(n: Number) -> isize {
    let (range, stored) = (
        n.range(),
        defaults().integerForKey(&NSString::from_str(n.key())),
    );
    // Someone who sets a limit of the history to zero wants no limit.
    if stored == 0 && matches!(n, Number::MaxItems | Number::RetentionDays) {
        return *range.end();
    }
    stored.clamp(*range.start(), *range.end())
}

pub fn set_number(n: Number, value: isize) {
    let value = value.clamp(*n.range().start(), *n.range().end());
    defaults().setInteger_forKey(value, &NSString::from_str(n.key()));
}

pub fn max_items() -> usize {
    number(Number::MaxItems) as usize
}

pub fn retention_days() -> f64 {
    number(Number::RetentionDays) as f64
}

/// Key code and modifiers of the keyboard shortcut, in Carbon terms.
pub fn hotkey() -> (u32, u32) {
    let number = |key: &str, max: isize| {
        defaults()
            .integerForKey(&NSString::from_str(key))
            .clamp(0, max) as u32
    };
    (number(HOTKEY_CODE, 127), number(HOTKEY_MODIFIERS, 0xffff))
}

pub fn set_hotkey((code, modifiers): (u32, u32)) {
    for (key, value) in [(HOTKEY_CODE, code), (HOTKEY_MODIFIERS, modifiers)] {
        defaults().setInteger_forKey(value as isize, &NSString::from_str(key));
    }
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
