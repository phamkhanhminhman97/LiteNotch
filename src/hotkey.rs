//! A system-wide keyboard shortcut through the Carbon hot key API, which needs no permission.

use std::cell::Cell;
use std::ffi::c_void;

use objc2_app_kit::NSEventModifierFlags;

use crate::app::app;

#[repr(C)]
struct EventHotKeyId {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventTypeSpec {
    class: u32,
    kind: u32,
}

type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: Handler,
        count: usize,
        types: *const EventTypeSpec,
        user_data: *mut c_void,
        out_handler: *mut *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyId,
        target: *mut c_void,
        options: u32,
        out_hot_key: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(hot_key: *mut c_void) -> i32;
}

const EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const EVENT_HOT_KEY_PRESSED: u32 = 5;
const COMMAND: u32 = 256;
const SHIFT: u32 = 512;
const OPTION: u32 = 2048;
const CONTROL: u32 = 4096;

extern "C" fn pressed(_call: *mut c_void, _event: *mut c_void, _data: *mut c_void) -> i32 {
    app().hotkey_pressed();
    0
}

/// The shortcut that is registered, if any.
#[derive(Default)]
pub struct Hotkey {
    has_handler: Cell<bool>,
    registered: Cell<Option<*mut c_void>>,
}

impl Hotkey {
    /// Takes the place of the shortcut that was registered before. Returns false when macOS
    /// refuses it.
    pub fn register(&self, (key_code, modifiers): (u32, u32)) -> bool {
        self.unregister();
        let id = EventHotKeyId {
            signature: u32::from_be_bytes(*b"LNch"),
            id: 1,
        };
        let mut hot_key = std::ptr::null_mut();
        let result = unsafe {
            let target = GetApplicationEventTarget();
            if !self.has_handler.replace(true) {
                let spec = EventTypeSpec {
                    class: EVENT_CLASS_KEYBOARD,
                    kind: EVENT_HOT_KEY_PRESSED,
                };
                let (data, handler) = (std::ptr::null_mut(), std::ptr::null_mut());
                InstallEventHandler(target, pressed, 1, &spec, data, handler);
            }
            RegisterEventHotKey(key_code, modifiers, id, target, 0, &mut hot_key)
        };
        if result == 0 {
            self.registered.set(Some(hot_key));
        }
        result == 0
    }

    pub fn unregister(&self) {
        if let Some(hot_key) = self.registered.take() {
            unsafe { UnregisterEventHotKey(hot_key) };
        }
    }

    pub fn is_registered(&self) -> bool {
        self.registered.get().is_some()
    }
}

/// The modifier keys of an event in Carbon terms.
pub fn modifiers(flags: NSEventModifierFlags) -> u32 {
    [
        (NSEventModifierFlags::Command, COMMAND),
        (NSEventModifierFlags::Shift, SHIFT),
        (NSEventModifierFlags::Option, OPTION),
        (NSEventModifierFlags::Control, CONTROL),
    ]
    .into_iter()
    .filter(|(flag, _)| flags.contains(*flag))
    .map(|(_, code)| code)
    .sum()
}

/// Whether other programs keep working with this as a shortcut. A plain letter would no longer
/// reach them, and Shift alone still types.
pub fn is_usable((code, modifiers): (u32, u32)) -> bool {
    modifiers & (COMMAND | OPTION | CONTROL) != 0 || function_key(code).is_some()
}

/// The shortcut the way menus write it.
pub fn name((code, modifiers): (u32, u32)) -> String {
    let mut out: String = [
        (CONTROL, '\u{2303}'),
        (OPTION, '\u{2325}'),
        (SHIFT, '\u{21e7}'),
        (COMMAND, '\u{2318}'),
    ]
    .into_iter()
    .filter(|(flag, _)| modifiers & flag != 0)
    .map(|(_, symbol)| symbol)
    .collect();
    out.push_str(&key_name(code));
    out
}

fn function_key(code: u32) -> Option<usize> {
    const CODES: [u32; 12] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];
    CODES.iter().position(|c| *c == code).map(|i| i + 1)
}

/// Name of a key on an ANSI keyboard. A code stands for a place on the keyboard.
fn key_name(code: u32) -> String {
    const KEYS: [&str; 51] = [
        "A", "S", "D", "F", "H", "G", "Z", "X", "C", "V", "\u{a7}", "B", "Q", "W", "E", "R", "Y",
        "T", "1", "2", "3", "4", "6", "5", "=", "9", "7", "-", "8", "0", "]", "O", "U", "[", "I",
        "P", "Return", "L", "J", "'", "K", ";", "\\", ",", "/", "N", "M", ".", "Tab", "Space", "`",
    ];
    const ARROWS: [&str; 4] = ["\u{2190}", "\u{2192}", "\u{2193}", "\u{2191}"];
    if let Some(number) = function_key(code) {
        return format!("F{number}");
    }
    match code {
        0..=50 => KEYS[code as usize].to_string(),
        123..=126 => ARROWS[code as usize - 123].to_string(),
        _ => format!("Key {code}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_shortcuts_like_a_menu() {
        assert_eq!(name((9, COMMAND + SHIFT)), "\u{21e7}\u{2318}V");
        assert_eq!(name((49, OPTION)), "\u{2325}Space");
        assert_eq!(name((96, 0)), "F5");
        assert_eq!(name((124, CONTROL + COMMAND)), "\u{2303}\u{2318}\u{2192}");
        assert_eq!(name((50, COMMAND)), "\u{2318}`");
        assert_eq!(name((83, COMMAND)), "\u{2318}Key 83");
    }

    #[test]
    fn keeps_typing_keys_out() {
        assert!(is_usable((9, COMMAND)));
        assert!(is_usable((96, 0)));
        assert!(!is_usable((9, 0)));
        assert!(!is_usable((9, SHIFT)));
        let flags = NSEventModifierFlags::Command | NSEventModifierFlags::CapsLock;
        assert_eq!(modifiers(flags), COMMAND);
    }
}
