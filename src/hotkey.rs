//! A system-wide keyboard shortcut through the Carbon hot key API, which needs no permission.

use std::ffi::c_void;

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
}

const EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const EVENT_HOT_KEY_PRESSED: u32 = 5;

extern "C" fn pressed(_call: *mut c_void, _event: *mut c_void, _data: *mut c_void) -> i32 {
    app().hotkey_pressed();
    0
}

/// Registers the shortcut. Carbon modifiers: Command 256, Shift 512, Option 2048, Control 4096.
pub fn register(key_code: u32, modifiers: u32) -> bool {
    let spec = EventTypeSpec {
        class: EVENT_CLASS_KEYBOARD,
        kind: EVENT_HOT_KEY_PRESSED,
    };
    let id = EventHotKeyId {
        signature: u32::from_be_bytes(*b"LNch"),
        id: 1,
    };
    let mut hot_key = std::ptr::null_mut();
    unsafe {
        let target = GetApplicationEventTarget();
        InstallEventHandler(
            target,
            pressed,
            1,
            &spec,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ) == 0
            && RegisterEventHotKey(key_code, modifiers, id, target, 0, &mut hot_key) == 0
    }
}
