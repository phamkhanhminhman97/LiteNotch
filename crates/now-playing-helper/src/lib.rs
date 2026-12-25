//! Runs inside /usr/bin/perl, which MediaRemote still answers on macOS 15.4 and later.
//! Prints what is playing to standard output and exits. The now-playing crate parses the output.

use std::ffi::{c_char, c_int, c_uint, c_void};
use std::io::Write;
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::sel;
use objc2_foundation::{NSData, NSDate, NSDictionary, NSNumber, NSString};

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
    fn alarm(seconds: c_uint) -> c_uint;
    fn _exit(status: c_int) -> !;
}

const TIMEOUT: Duration = Duration::from_millis(1200);
const ARTWORK_RETRIES: u32 = 4;
const ARTWORK_WAIT: Duration = Duration::from_millis(150);

struct Info {
    title: String,
    artist: String,
    album: String,
    duration: f64,
    elapsed: f64,
    rate: f64,
    has_artwork: bool,
    artwork: Vec<u8>,
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

fn read(info: &NSDictionary<NSString, AnyObject>) -> Info {
    let get = |key: &str| info.objectForKey(&NSString::from_str(key));
    let string = |key: &str| {
        get(key)
            .and_then(|o| o.downcast::<NSString>().ok())
            .map(|s| one_line(&s.to_string()))
            .unwrap_or_default()
    };
    let number = |key: &str| {
        get(key)
            .and_then(|o| o.downcast::<NSNumber>().ok())
            .map_or(0.0, |n| n.as_f64())
    };
    let rate = number("kMRMediaRemoteNowPlayingInfoPlaybackRate");
    // The elapsed time was measured at the timestamp, so it is advanced to now.
    let age = get("kMRMediaRemoteNowPlayingInfoTimestamp")
        .and_then(|o| o.downcast::<NSDate>().ok())
        .map_or(0.0, |d| -d.timeIntervalSinceNow());
    Info {
        title: string("kMRMediaRemoteNowPlayingInfoTitle"),
        artist: string("kMRMediaRemoteNowPlayingInfoArtist"),
        album: string("kMRMediaRemoteNowPlayingInfoAlbum"),
        duration: number("kMRMediaRemoteNowPlayingInfoDuration"),
        elapsed: number("kMRMediaRemoteNowPlayingInfoElapsedTime") + age.max(0.0) * rate,
        rate,
        has_artwork: get("kMRMediaRemoteNowPlayingInfoArtworkIdentifier").is_some(),
        artwork: get("kMRMediaRemoteNowPlayingInfoArtworkData")
            .and_then(|o| o.downcast::<NSData>().ok())
            .map(|d| d.to_vec())
            .unwrap_or_default(),
    }
}

/// Bundle identifier of the app behind a now playing client. A browser plays through a helper
/// process, and then the parent is the app the user knows.
fn bundle_id(client: *mut AnyObject) -> String {
    let string = |selector: Sel| -> Option<String> {
        unsafe {
            let responds: bool = msg_send![client, respondsToSelector: selector];
            if !responds {
                return None;
            }
            let value: *mut NSString = msg_send![client, performSelector: selector];
            value
                .as_ref()
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty())
        }
    };
    if client.is_null() {
        return String::new();
    }
    string(sel!(parentApplicationBundleIdentifier))
        .or_else(|| string(sel!(bundleIdentifier)))
        .unwrap_or_default()
}

fn collect() -> Option<(Info, bool, String)> {
    type Getter = unsafe extern "C" fn(*mut c_void, *const c_void);
    let (get_info, get_playing, get_client, queue) = unsafe {
        let handle = dlopen(
            c"/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote".as_ptr(),
            1,
        );
        let info = dlsym(handle, c"MRMediaRemoteGetNowPlayingInfo".as_ptr());
        let playing = dlsym(
            handle,
            c"MRMediaRemoteGetNowPlayingApplicationIsPlaying".as_ptr(),
        );
        let client = dlsym(handle, c"MRMediaRemoteGetNowPlayingClient".as_ptr());
        if info.is_null() || playing.is_null() || client.is_null() {
            return None;
        }
        (
            std::mem::transmute::<*mut c_void, Getter>(info),
            std::mem::transmute::<*mut c_void, Getter>(playing),
            std::mem::transmute::<*mut c_void, Getter>(client),
            dispatch_get_global_queue(0, 0),
        )
    };

    let (tx, rx) = mpsc::channel();
    let block = RcBlock::new(move |info: *mut NSDictionary<NSString, AnyObject>| {
        let _ = tx.send(unsafe { Retained::retain(info) }.map(|info| read(&info)));
    });
    let fetch = || {
        unsafe { get_info(queue, &*block as *const _ as *const c_void) };
        rx.recv_timeout(TIMEOUT).ok().flatten()
    };
    let mut info = fetch()?;
    // The first request only starts the artwork download. The picture arrives with a later one.
    for _ in 0..ARTWORK_RETRIES {
        if !info.has_artwork || !info.artwork.is_empty() {
            break;
        }
        std::thread::sleep(ARTWORK_WAIT);
        info = fetch()?;
    }

    let (tx, rx) = mpsc::channel();
    let block = RcBlock::new(move |playing: u8| {
        let _ = tx.send(playing != 0);
    });
    unsafe { get_playing(queue, &*block as *const _ as *const c_void) };
    let playing = rx.recv_timeout(TIMEOUT).unwrap_or(info.rate > 0.0);

    let (tx, rx) = mpsc::channel();
    let block = RcBlock::new(move |client: *mut AnyObject| {
        let _ = tx.send(bundle_id(client));
    });
    unsafe { get_client(queue, &*block as *const _ as *const c_void) };
    let client = rx.recv_timeout(TIMEOUT).unwrap_or_default();
    Some((info, playing, client))
}

/// Perl calls this as an XSUB. It never returns, because it does not keep the Perl stack in order.
#[unsafe(no_mangle)]
pub extern "C" fn litenotch_now_playing() {
    // Ends the process if MediaRemote never answers.
    unsafe { alarm(5) };
    let mut out = Vec::new();
    match collect() {
        Some((info, playing, client)) if !info.title.is_empty() => {
            let _ = write!(
                out,
                "title={}\nartist={}\nalbum={}\nclient={}\nduration={}\nelapsed={}\nplaying={}\nartwork={}\n",
                info.title,
                info.artist,
                info.album,
                one_line(&client),
                info.duration,
                info.elapsed,
                u8::from(playing),
                info.artwork.len()
            );
            out.extend_from_slice(&info.artwork);
        }
        _ => out.extend_from_slice(b"none\n"),
    }
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(&out);
    let _ = stdout.flush();
    unsafe { _exit(0) }
}
