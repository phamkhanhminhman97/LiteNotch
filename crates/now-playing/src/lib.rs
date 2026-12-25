//! Reads what the Mac is playing and sends transport commands.
//!
//! Since macOS 15.4 the MediaRemote framework only answers Apple's own processes, so the
//! query runs a small library inside /usr/bin/perl. Commands still work from any process.

use std::ffi::{c_char, c_int, c_void};
use std::path::Path;
use std::process::{Command as Process, Stdio};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Bundle identifier of the app that plays, when the system reports one.
    pub app_bundle_id: Option<String>,
    pub is_playing: bool,
    pub duration: Option<f64>,
    /// Seconds into the track at the moment of the query.
    pub elapsed: Option<f64>,
    /// Encoded image bytes (PNG or JPEG) when the player provides artwork.
    pub artwork: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    PlayPause,
    Next,
    Previous,
}

const PERL: &str = "/usr/bin/perl";
const LOADER: &str = "my $h = DynaLoader::dl_load_file($ARGV[0], 0) or die DynaLoader::dl_error(); \
my $s = DynaLoader::dl_find_symbol($h, 'litenotch_now_playing') or die DynaLoader::dl_error(); \
DynaLoader::dl_install_xsub('main::now_playing', $s); main::now_playing();";

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

fn media_remote() -> *mut c_void {
    unsafe {
        dlopen(
            c"/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote".as_ptr(),
            1,
        )
    }
}

/// One-shot query through the helper library. Takes 20 ms to about a second, so call it off the main thread.
pub fn query(helper: &Path) -> Option<NowPlaying> {
    let output = Process::new(PERL)
        .arg("-MDynaLoader")
        .arg("-e")
        .arg(LOADER)
        .arg(helper)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    parse(&output.stdout)
}

/// Parses the helper output: "key=value" lines, then the artwork bytes announced by the last line.
pub fn parse(output: &[u8]) -> Option<NowPlaying> {
    let mut np = NowPlaying::default();
    let mut rest = output;
    loop {
        let end = rest.iter().position(|b| *b == b'\n')?;
        let line = std::str::from_utf8(&rest[..end]).ok()?;
        rest = &rest[end + 1..];
        let (key, value) = line.split_once('=')?;
        let positive = |v: &str| v.parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0);
        match key {
            "title" => np.title = value.to_string(),
            "artist" => np.artist = value.to_string(),
            "album" => np.album = value.to_string(),
            "client" => np.app_bundle_id = (!value.is_empty()).then(|| value.to_string()),
            "duration" => np.duration = positive(value),
            "elapsed" => {
                np.elapsed = value
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && *n >= 0.0)
            }
            "playing" => np.is_playing = value == "1",
            "artwork" => {
                let len: usize = value.parse().ok()?;
                if len > 0 {
                    np.artwork = Some(rest.get(..len)?.to_vec());
                }
                break;
            }
            _ => {}
        }
    }
    (!np.title.is_empty()).then_some(np)
}

/// Returns false when the command could not be delivered.
pub fn send(command: Command) -> bool {
    let code: u32 = match command {
        Command::PlayPause => 2,
        Command::Next => 4,
        Command::Previous => 5,
    };
    unsafe {
        let symbol = dlsym(media_remote(), c"MRMediaRemoteSendCommand".as_ptr());
        if symbol.is_null() {
            return false;
        }
        let send: unsafe extern "C" fn(u32, *const c_void) -> u8 = std::mem::transmute(symbol);
        send(code, std::ptr::null()) != 0
    }
}

/// Reads the track from the notification that Spotify and Apple Music post when playback changes.
pub fn from_notification(name: &str, info: &[(String, String)]) -> Option<NowPlaying> {
    if name != SPOTIFY_NOTIFICATION && name != MUSIC_NOTIFICATION {
        return None;
    }
    let get = |key: &str| {
        info.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let np = NowPlaying {
        title: get("Name"),
        artist: get("Artist"),
        album: get("Album"),
        is_playing: get("Player State") == "Playing",
        ..NowPlaying::default()
    };
    (!np.title.is_empty()).then_some(np)
}

pub const SPOTIFY_NOTIFICATION: &str = "com.spotify.client.PlaybackStateChanged";
pub const MUSIC_NOTIFICATION: &str = "com.apple.Music.playerInfo";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_track_with_artwork() {
        let mut out = b"title=So What\nartist=Miles Davis\nalbum=Kind of Blue\nclient=com.apple.Music\nduration=545.5\nelapsed=12.25\nplaying=1\nartwork=4\n".to_vec();
        out.extend_from_slice(&[0xff, 0xd8, 0x0a, 0x00]);
        let np = parse(&out).unwrap();
        assert_eq!(np.title, "So What");
        assert_eq!(np.artist, "Miles Davis");
        assert_eq!(np.album, "Kind of Blue");
        assert_eq!(np.app_bundle_id.as_deref(), Some("com.apple.Music"));
        assert_eq!(np.duration, Some(545.5));
        assert_eq!(np.elapsed, Some(12.25));
        assert!(np.is_playing);
        // The artwork may contain newline bytes, so it is taken by length.
        assert_eq!(np.artwork, Some(vec![0xff, 0xd8, 0x0a, 0x00]));
    }

    #[test]
    fn parses_track_without_artwork_or_times() {
        let np = parse(
            b"title=a=b\nartist=\nalbum=\nclient=\nduration=0\nelapsed=0\nplaying=0\nartwork=0\n",
        )
        .unwrap();
        assert_eq!(np.title, "a=b");
        assert_eq!(np.app_bundle_id, None);
        assert_eq!(np.duration, None);
        assert_eq!(np.elapsed, Some(0.0));
        assert!(!np.is_playing);
        assert_eq!(np.artwork, None);
    }

    #[test]
    fn rejects_empty_and_broken_output() {
        assert_eq!(parse(b"none\n"), None);
        assert_eq!(parse(b""), None);
        assert_eq!(parse(b"title=x\nartist=y\n"), None);
        assert_eq!(parse(b"title=x\nartwork=10\nabc"), None);
        assert_eq!(parse(b"title=\nartwork=0\n"), None);
        assert_eq!(
            parse(b"title=x\nduration=NaN\nelapsed=-3\nartwork=0\n")
                .unwrap()
                .duration,
            None
        );
        assert_eq!(
            parse(b"title=x\nduration=NaN\nelapsed=-3\nartwork=0\n")
                .unwrap()
                .elapsed,
            None
        );
    }

    #[test]
    fn reads_player_notifications() {
        let info = |state: &str| {
            vec![
                ("Name".to_string(), "Blue in Green".to_string()),
                ("Artist".to_string(), "Miles Davis".to_string()),
                ("Player State".to_string(), state.to_string()),
            ]
        };
        let np = from_notification(SPOTIFY_NOTIFICATION, &info("Playing")).unwrap();
        assert_eq!(
            (np.title.as_str(), np.artist.as_str(), np.is_playing),
            ("Blue in Green", "Miles Davis", true)
        );
        assert!(
            !from_notification(MUSIC_NOTIFICATION, &info("Paused"))
                .unwrap()
                .is_playing
        );
        assert_eq!(
            from_notification("com.example.other", &info("Playing")),
            None
        );
        assert_eq!(from_notification(SPOTIFY_NOTIFICATION, &[]), None);
    }
}
