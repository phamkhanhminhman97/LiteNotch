//! What is playing: the shared state and the page that shows it.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use dispatch2::DispatchQueue;
use now_playing::{Command, MUSIC_NOTIFICATION, NowPlaying, SPOTIFY_NOTIFICATION};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{NSEvent, NSImage, NSRunningApplication};
use objc2_foundation::{NSData, NSNotification, NSPoint, NSRect, NSString, NSTimer};

use crate::activity::{Activity, short};
use crate::app::{app, now};
use crate::classify::content_hash;
use crate::draw::{
    Rgba, Text, Weight, contains, draw_image, draw_image_fill, draw_symbol, fill_circle,
    fill_rrect, rect,
};
use crate::notch::{BODY_H, Notch, OPEN_W, Page};
use crate::objc::{Canvas, Handler, after, ns, on_distributed, timer};
use crate::settings::{self, Flag};

/// The page asks the system again after this many one-second ticks.
const REFRESH_TICKS: u32 = 5;
const PINK: Rgba = Rgba(1.0, 0.33, 0.52, 1.0);

#[derive(Default)]
pub struct Media {
    pub(crate) now: RefCell<Option<NowPlaying>>,
    pub(crate) artwork: RefCell<Option<Retained<NSImage>>>,
    artwork_hash: Cell<i64>,
    pub(crate) fetched_at: Cell<f64>,
    busy: Cell<bool>,
    ticker: RefCell<Option<Retained<NSTimer>>>,
    ticks: Cell<u32>,
    last_title: RefCell<String>,
}

fn helper_path() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let dir = exe.parent().map(PathBuf::from).unwrap_or_default();
    let bundled = dir.join("../Frameworks/libnow_playing_helper.dylib");
    if bundled.exists() {
        bundled
    } else {
        dir.join("libnow_playing_helper.dylib")
    }
}

impl Media {
    /// Asks the system what is playing. The answer arrives through loaded.
    pub fn refresh(&self) {
        if self.busy.replace(true) {
            return;
        }
        let helper = helper_path();
        std::thread::spawn(move || {
            let np = now_playing::query(&helper);
            DispatchQueue::main().exec_async(move || app().media.loaded(np));
        });
    }

    fn loaded(&self, np: Option<NowPlaying>) {
        self.busy.set(false);
        self.fetched_at.set(now());
        let bytes = np
            .as_ref()
            .and_then(|np| np.artwork.as_deref())
            .unwrap_or_default();
        let hash = content_hash(0, bytes);
        if hash != self.artwork_hash.replace(hash) {
            let image = (!bytes.is_empty())
                .then(|| NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes)))
                .flatten();
            *self.artwork.borrow_mut() = image;
        }
        // The decoded picture is kept, so the encoded bytes can go.
        let mut now = self.now.borrow_mut();
        // Some browsers leave the length out of later reports about the same song.
        let known = np.as_ref().and_then(|np| {
            let same = |old: &&NowPlaying| old.title == np.title && old.artist == np.artist;
            now.as_ref().filter(same).and_then(|old| old.duration)
        });
        *now = np.map(|np| NowPlaying {
            artwork: None,
            duration: np.duration.or(known),
            ..np
        });
        drop(now);
        app().media_changed();
    }

    /// Runs the one-second ticker only while a media page is on screen.
    pub fn set_visible(&self, visible: bool) {
        let running = self.ticker.borrow().is_some();
        if visible && !running {
            self.ticks.set(0);
            *self.ticker.borrow_mut() = Some(timer(1.0, true, || app().media.tick()));
        } else if !visible
            && running
            && let Some(ticker) = self.ticker.borrow_mut().take()
        {
            ticker.invalidate();
        }
    }

    fn tick(&self) {
        let ticks = self.ticks.get() + 1;
        self.ticks.set(ticks);
        if ticks.is_multiple_of(REFRESH_TICKS) {
            self.refresh();
        } else if self.now.borrow().as_ref().is_some_and(|np| np.is_playing) {
            app().media_changed();
        }
    }

    fn elapsed_now(&self, np: &NowPlaying) -> Option<f64> {
        let since = if np.is_playing {
            now() - self.fetched_at.get()
        } else {
            0.0
        };
        np.elapsed.map(|elapsed| elapsed + since.max(0.0))
    }

    fn command(&self, command: Command) {
        if !now_playing::send(command) {
            return;
        }
        if command == Command::PlayPause {
            // Shown at once. The refresh below corrects it if the player disagreed.
            if let Some(np) = self.now.borrow_mut().as_mut() {
                np.elapsed = self.elapsed_now(np);
                np.is_playing = !np.is_playing;
            }
            self.fetched_at.set(now());
            app().media_changed();
        }
        let _ = after(0.5, || app().media.refresh());
    }

    /// A player announced a track through a distributed notification.
    fn announced(&self, np: NowPlaying) {
        let is_new = np.is_playing && *self.last_title.borrow() != np.title;
        if is_new {
            *self.last_title.borrow_mut() = np.title.clone();
            if settings::get(Flag::MusicActivity) {
                let song = Activity::new("music.note", PINK, short(&np.title, 22));
                app().activities.flash(song.on(Page::Media), 3.0);
            }
        }
        if self.ticker.borrow().is_some() {
            self.refresh();
        }
    }
}

/// Listens for the track announcements of Spotify and Apple Music.
pub fn watch_players(mtm: MainThreadMarker) {
    let announced = |note: &NSNotification| {
        let Some(info) = note.userInfo() else { return };
        let pairs: Vec<(String, String)> = ["Name", "Artist", "Album", "Player State"]
            .iter()
            .filter_map(|key| {
                let value = info
                    .objectForKey(&*ns(key) as &AnyObject)?
                    .downcast::<NSString>()
                    .ok()?;
                Some((key.to_string(), value.to_string()))
            })
            .collect();
        if let Some(np) = now_playing::from_notification(&note.name().to_string(), &pairs) {
            app().media.announced(np);
        }
    };
    for name in [SPOTIFY_NOTIFICATION, MUSIC_NOTIFICATION] {
        on_distributed(mtm, name, announced);
    }
}

fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

const TILE: f64 = 118.0;
const TEXT_X: f64 = 152.0;
const TEXT_W: f64 = 372.0;

fn buttons() -> [(Command, NSRect); 3] {
    [
        (Command::Previous, rect(548.0, 52.0, 40.0, 40.0)),
        (Command::PlayPause, rect(594.0, 46.0, 52.0, 52.0)),
        (Command::Next, rect(652.0, 52.0, 40.0, 40.0)),
    ]
}

pub struct MediaPage {
    pub view: Retained<Canvas>,
}

struct MediaHandler;

impl Handler for MediaHandler {
    fn draw(&self, _view: &Canvas, _dirty: NSRect) {
        let media = &app().media;
        let now = media.now.borrow();
        let Some(np) = now.as_ref() else {
            draw_symbol(
                "music.note",
                26.0,
                Rgba::white(0.25),
                rect(0.0, 28.0, OPEN_W, 40.0),
            );
            Text::new(13.0, Rgba::white(0.85))
                .weight(Weight::Semibold)
                .center()
                .draw("Nothing is playing", rect(0.0, 76.0, OPEN_W, 18.0));
            return;
        };
        let tile = rect(18.0, 14.0, TILE, TILE);
        match media.artwork.borrow().as_ref() {
            Some(image) => draw_image_fill(image, tile, 14.0),
            None => {
                fill_rrect(tile, 14.0, Rgba::white(0.08));
                draw_symbol("music.note", 34.0, Rgba::white(0.3), tile);
            }
        }
        Text::new(15.0, Rgba::WHITE)
            .weight(Weight::Semibold)
            .draw(&np.title, rect(TEXT_X, 20.0, TEXT_W, 20.0));
        Text::new(12.5, Rgba::white(0.6)).draw(&np.artist, rect(TEXT_X, 43.0, TEXT_W, 17.0));
        Text::new(11.5, Rgba::white(0.38)).draw(&np.album, rect(TEXT_X, 62.0, TEXT_W, 16.0));

        if let (Some(duration), Some(elapsed)) = (np.duration, media.elapsed_now(np)) {
            let elapsed = elapsed.min(duration);
            fill_rrect(rect(TEXT_X, 92.0, TEXT_W, 4.0), 2.0, Rgba::white(0.14));
            fill_rrect(
                rect(TEXT_X, 92.0, (TEXT_W * elapsed / duration).max(4.0), 4.0),
                2.0,
                Rgba::white(0.85),
            );
            let time = Text::new(10.0, Rgba::white(0.45)).weight(Weight::Medium);
            time.draw(&clock(elapsed), rect(TEXT_X, 101.0, 70.0, 13.0));
            time.right().draw(
                &clock(duration),
                rect(TEXT_X + TEXT_W - 70.0, 101.0, 70.0, 13.0),
            );
        }
        if let Some(client) = np.app_bundle_id.as_ref() {
            let mut x = TEXT_X;
            if let Some(icon) = app().cache.app_icon(client) {
                draw_image(&icon, rect(x, 118.0, 14.0, 14.0), 1.0);
                x += 19.0;
            }
            let name = NSRunningApplication::runningApplicationsWithBundleIdentifier(&ns(client))
                .iter()
                .next()
                .and_then(|a| a.localizedName())
                .map_or_else(|| client.clone(), |n| n.to_string());
            Text::new(10.5, Rgba::white(0.4)).draw(&name, rect(x, 118.0, 220.0, 14.0));
        }

        for (command, r) in buttons() {
            let (icon, size) = match command {
                Command::Previous => ("backward.fill", 15.0),
                Command::Next => ("forward.fill", 15.0),
                Command::PlayPause => (
                    if np.is_playing {
                        "pause.fill"
                    } else {
                        "play.fill"
                    },
                    20.0,
                ),
            };
            if command == Command::PlayPause {
                fill_circle(
                    NSPoint::new(
                        r.origin.x + r.size.width / 2.0,
                        r.origin.y + r.size.height / 2.0,
                    ),
                    26.0,
                    Rgba::white(0.1),
                );
            }
            draw_symbol(icon, size, Rgba::WHITE, r);
        }
    }

    fn mouse_up(&self, _view: &Canvas, p: NSPoint, _ev: &NSEvent) {
        if app().media.now.borrow().is_none() {
            return;
        }
        if let Some((command, _)) = buttons().into_iter().find(|(_, r)| contains(*r, p)) {
            app().media.command(command);
        }
    }
}

impl MediaPage {
    pub fn new(mtm: MainThreadMarker, notch: &Notch) -> MediaPage {
        let view = Canvas::new(mtm, rect(0.0, notch.geom.strip_h(), OPEN_W, BODY_H));
        view.set_handler(std::rc::Rc::new(MediaHandler));
        view.setHidden(true);
        MediaPage { view }
    }
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn formats_clock() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(59.9), "0:59");
        assert_eq!(clock(545.5), "9:05");
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(clock(-4.0), "0:00");
    }
}
