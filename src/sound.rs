//! Volume and output devices. Core Audio tells about every change, so nothing runs in between.

use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::c_void;
use std::mem::size_of;

use block2::{Block, RcBlock};
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2_foundation::{NSString, NSTimer};

use crate::activity::{Activity, short};
use crate::app::{app, now};
use crate::draw::Rgba;
use crate::objc::after;
use crate::settings::{self, Flag};

/// Connecting headphones changes the device list and the output several times in a row.
const SETTLE_SECONDS: f64 = 0.5;
/// A device that just became the output reports its volume, which nobody changed.
const NEW_DEVICE_SECONDS: f64 = 2.0;
const MAX_NAME_CHARS: usize = 20;

/// AudioObjectPropertyAddress, always for the main element.
#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

const fn code(text: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*text)
}

const fn address(selector: &[u8; 4], scope: &[u8; 4]) -> Address {
    Address {
        selector: code(selector),
        scope: code(scope),
        element: 0,
    }
}

/// kAudioObjectSystemObject.
const SYSTEM: u32 = 1;
const DEFAULT_OUTPUT: Address = address(b"dOut", b"glob");
const DEVICES: Address = address(b"dev#", b"glob");
const NAME: Address = address(b"lnam", b"glob");
const UID: Address = address(b"uid ", b"glob");
const TRANSPORT: Address = address(b"tran", b"glob");
const TERMINAL: Address = address(b"term", b"glob");
const STREAMS: Address = address(b"stm#", b"outp");
const MUTE: Address = address(b"mute", b"outp");
/// The volume that the keyboard changes, also on devices with a volume for each channel.
const VOLUME: Address = address(b"vmvc", b"outp");

type Listener = Block<dyn Fn(u32, *const c_void)>;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyDataSize(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectAddPropertyListenerBlock(
        object: u32,
        address: *const Address,
        queue: *const c_void,
        listener: &Listener,
    ) -> i32;
    fn AudioObjectRemovePropertyListenerBlock(
        object: u32,
        address: *const Address,
        queue: *const c_void,
        listener: &Listener,
    ) -> i32;
}

/// The queue that listeners are called on.
fn main_queue() -> *const c_void {
    std::ptr::from_ref(DispatchQueue::main()).cast()
}

/// A property that is one number.
fn number<T: Copy + Default>(object: u32, address: &Address) -> Option<T> {
    let mut value = T::default();
    let mut size = size_of::<T>() as u32;
    // SAFETY: Core Audio writes at most the given size.
    let result = unsafe {
        let data = (&raw mut value).cast();
        AudioObjectGetPropertyData(object, address, 0, std::ptr::null(), &mut size, data)
    };
    (result == 0 && size as usize == size_of::<T>()).then_some(value)
}

/// A property that is a list of objects.
fn list(object: u32, address: &Address) -> Vec<u32> {
    let mut size = 0;
    unsafe { AudioObjectGetPropertyDataSize(object, address, 0, std::ptr::null(), &mut size) };
    let mut found = vec![0u32; size as usize / size_of::<u32>()];
    let result = unsafe {
        let data = found.as_mut_ptr().cast();
        AudioObjectGetPropertyData(object, address, 0, std::ptr::null(), &mut size, data)
    };
    found.truncate(if result == 0 {
        size as usize / size_of::<u32>()
    } else {
        0
    });
    found
}

fn text(object: u32, address: &Address) -> Option<String> {
    let found = number::<usize>(object, address)? as *mut NSString;
    // SAFETY: the property is a CFString that the caller owns.
    unsafe { Retained::from_raw(found) }.map(|s| s.to_string())
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Volume {
    /// From 0 to 1.
    level: f64,
    muted: bool,
}

impl Volume {
    /// None for a device without a volume, such as most displays.
    fn of(device: u32) -> Option<Volume> {
        Some(Volume {
            level: f64::from(number::<f32>(device, &VOLUME)?).clamp(0.0, 1.0),
            muted: number::<u32>(device, &MUTE).is_some_and(|muted| muted != 0),
        })
    }

    fn activity(self) -> Activity {
        if self.muted {
            return Activity::gauge("speaker.slash.fill", "Mute", 0.0);
        }
        let percent = (self.level * 100.0).round();
        let icon = match percent as u32 {
            0 => "speaker.fill",
            1..34 => "speaker.wave.1.fill",
            34..67 => "speaker.wave.2.fill",
            _ => "speaker.wave.3.fill",
        };
        Activity::gauge(icon, format!("{percent}%"), self.level)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Headphones,
    Speaker,
    Display,
}

impl Kind {
    fn of(device: u32) -> Kind {
        /// Terminal types of USB and of Core Audio.
        const HEADPHONES: [u32; 2] = [0x0302, code(b"hdph")];
        const SPEAKER: [u32; 2] = [0x0301, code(b"spkr")];
        let transport = number(device, &TRANSPORT).unwrap_or(0);
        let ends_in = |types: [u32; 2]| {
            list(device, &STREAMS)
                .iter()
                .filter_map(|stream| number(*stream, &TERMINAL))
                .any(|terminal| types.contains(&terminal))
        };
        if [code(b"hdmi"), code(b"dprt")].contains(&transport) {
            Kind::Display
        } else if ends_in(HEADPHONES) {
            Kind::Headphones
        } else if [code(b"blue"), code(b"blea")].contains(&transport) && !ends_in(SPEAKER) {
            // Many Bluetooth devices do not say what they are, and most are worn on the head.
            Kind::Headphones
        } else {
            Kind::Speaker
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Kind::Headphones => "headphones",
            Kind::Speaker => "hifispeaker.fill",
            Kind::Display => "display",
        }
    }
}

/// A device that plays sound.
#[derive(Clone, PartialEq, Debug)]
struct Output {
    /// Stays the same when a device comes back, unlike its number.
    uid: String,
    name: String,
    kind: Kind,
    /// Sound goes there now.
    current: bool,
}

fn outputs() -> Vec<Output> {
    let current = number(SYSTEM, &DEFAULT_OUTPUT).unwrap_or(0);
    list(SYSTEM, &DEVICES)
        .into_iter()
        .filter(|device| !list(*device, &STREAMS).is_empty())
        .filter_map(|device| {
            Some(Output {
                uid: text(device, &UID)?,
                name: text(device, &NAME)?,
                kind: Kind::of(device),
                current: device == current,
            })
        })
        .collect()
}

/// What is worth showing about a change of the devices. Headphones count when they come and go,
/// anything else when the sound moves there.
fn news(before: &[Output], after: &[Output]) -> Option<Activity> {
    let missing = |from: &[Output], output: &Output| from.iter().all(|o| o.uid != output.uid);
    let headphones = |o: &&Output| o.kind == Kind::Headphones;
    let show = |icon, tint, output: &Output| {
        Some(Activity::new(
            icon,
            tint,
            short(&output.name, MAX_NAME_CHARS),
        ))
    };
    if let Some(came) = after.iter().filter(headphones).find(|o| missing(before, o)) {
        return show(came.kind.icon(), Rgba::WHITE, came);
    }
    if let Some(gone) = before.iter().filter(headphones).find(|o| missing(after, o)) {
        return show("headphones.slash", Rgba::white(0.6), gone);
    }
    let current = after.iter().find(|o| o.current)?;
    let moved = before
        .iter()
        .find(|o| o.current)
        .is_some_and(|old| old.uid != current.uid);
    moved
        .then(|| show(current.kind.icon(), Rgba::WHITE, current))
        .flatten()
}

#[derive(Default)]
pub struct Sound {
    /// The output whose volume is followed.
    device: Cell<u32>,
    volume: Cell<Option<Volume>>,
    volume_listener: OnceCell<RcBlock<dyn Fn(u32, *const c_void)>>,
    outputs: RefCell<Vec<Output>>,
    settle: RefCell<Option<Retained<NSTimer>>>,
    /// Unix time at which the output last changed.
    moved_at: Cell<f64>,
}

impl Sound {
    pub fn start(&self) {
        let _ = self
            .volume_listener
            .set(RcBlock::new(|_, _| app().sound.volume_changed()));
        let changed = RcBlock::new(|_: u32, _: *const c_void| {
            let timer = after(SETTLE_SECONDS, || app().sound.devices_changed());
            if let Some(old) = app().sound.settle.borrow_mut().replace(timer) {
                old.invalidate();
            }
        });
        for address in [&DEFAULT_OUTPUT, &DEVICES] {
            // Core Audio keeps the block for the life of the process.
            unsafe { AudioObjectAddPropertyListenerBlock(SYSTEM, address, main_queue(), &changed) };
        }
        *self.outputs.borrow_mut() = outputs();
        self.follow_output();
    }

    /// Moves the volume listener to the device that plays now.
    fn follow_output(&self) {
        let device = number(SYSTEM, &DEFAULT_OUTPUT).unwrap_or(0);
        let old = self.device.replace(device);
        if let Some(listener) = self.volume_listener.get()
            && device != old
        {
            for address in [&VOLUME, &MUTE] {
                // A device that is gone or has no volume refuses, which changes nothing.
                unsafe {
                    AudioObjectRemovePropertyListenerBlock(old, address, main_queue(), listener);
                    AudioObjectAddPropertyListenerBlock(device, address, main_queue(), listener);
                }
            }
        }
        self.volume.set(Volume::of(device));
    }

    fn devices_changed(&self) {
        self.follow_output();
        let after = outputs();
        let before = self.outputs.replace(after.clone());
        if let Some(activity) = news(&before, &after) {
            self.moved_at.set(now());
            if settings::get(Flag::OutputActivity) {
                app().activities.flash(activity, 2.6);
            }
        }
    }

    fn volume_changed(&self) {
        let volume = Volume::of(self.device.get());
        // One press of a key is reported several times.
        if volume == self.volume.replace(volume) || now() - self.moved_at.get() < NEW_DEVICE_SECONDS
        {
            return;
        }
        if let (true, Some(volume)) = (settings::get(Flag::VolumeActivity), volume) {
            app().activities.flash(volume.activity(), 1.6);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(uid: &str, kind: Kind, current: bool) -> Output {
        Output {
            uid: uid.to_string(),
            name: format!("The {uid}"),
            kind,
            current,
        }
    }

    #[test]
    fn tells_about_headphones_and_where_the_sound_goes() {
        let told = |before: &[Output], after: &[Output]| {
            news(before, after).map(|a| (a.icon, a.label.clone()))
        };
        let speaker = |current| output("speaker", Kind::Speaker, current);
        let pods = |current| output("pods", Kind::Headphones, current);
        let screen = |current| output("screen", Kind::Display, current);

        let came = Some(("headphones", "The pods".to_string()));
        assert_eq!(told(&[speaker(true)], &[speaker(false), pods(true)]), came);
        // They can also connect without taking over the sound.
        assert_eq!(told(&[speaker(true)], &[speaker(true), pods(false)]), came);
        assert_eq!(
            told(&[speaker(false), pods(true)], &[speaker(true)]),
            Some(("headphones.slash", "The pods".to_string()))
        );
        // A display that is plugged in is news only when it takes the sound.
        assert_eq!(
            told(&[speaker(true)], &[speaker(true), screen(false)]),
            None
        );
        assert_eq!(
            told(
                &[speaker(true), screen(false)],
                &[speaker(false), screen(true)]
            ),
            Some(("display", "The screen".to_string()))
        );
        assert_eq!(told(&[speaker(true)], &[speaker(true)]), None);
    }

    #[test]
    fn shows_the_volume() {
        let shown = |level, muted| {
            let activity = Volume { level, muted }.activity();
            (activity.icon, activity.label, activity.level)
        };
        let label = |s: &str| s.to_string();
        assert_eq!(
            shown(0.4267, false),
            ("speaker.wave.2.fill", label("43%"), Some(0.4267))
        );
        assert_eq!(shown(0.0, false), ("speaker.fill", label("0%"), Some(0.0)));
        assert_eq!(
            shown(1.0, false),
            ("speaker.wave.3.fill", label("100%"), Some(1.0))
        );
        assert_eq!(
            shown(0.5, true),
            ("speaker.slash.fill", label("Mute"), Some(0.0))
        );
    }

    #[test]
    fn reads_the_devices_of_this_mac() {
        // A Mac without any output is possible, but at most one of them is current.
        let found = outputs();
        assert!(found.iter().filter(|o| o.current).count() <= 1);
        assert!(found.iter().all(|o| !o.uid.is_empty()));
    }
}
