//! Process-wide state. Everything lives on the main thread.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSApplicationDidChangeScreenParametersNotification, NSEvent, NSScreen,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSTimer};

use crate::activity::{self, Activities, Activity, GREEN, ORANGE};
use crate::agents::Agents;
use crate::brightness::Brightness;
use crate::clipboard::Monitor;
use crate::draw::{Rgba, is_on_screen};
use crate::focus::Focus;
use crate::hotkey;
use crate::images::Cache;
use crate::media::{self, Media};
use crate::notch::{Geom, Notch, Page};
use crate::objc::{Panel, after};
use crate::power::Power;
use crate::presence::{self, Presence};
use crate::settings::{self, Flag};
use crate::shelf::Shelf;
use crate::sound::Sound;
use crate::status::StatusItem;
use crate::store::Store;
use crate::system::System;

/// Old items are pruned once per this many captures.
const PRUNE_EVERY: u32 = 40;

pub struct App {
    pub mtm: MainThreadMarker,
    pub store: Store,
    pub cache: Cache,
    pub clip: Monitor,
    pub status: StatusItem,
    pub activities: Activities,
    pub agents: Agents,
    pub media: Media,
    pub power: Power,
    pub focus: Focus,
    pub shelf: Shelf,
    pub sound: Sound,
    pub brightness: Brightness,
    pub system: System,
    pub presence: Presence,
    notches: RefCell<Vec<Rc<Notch>>>,
    captures: Cell<u32>,
    screen_timer: RefCell<Option<Retained<NSTimer>>>,
    hotkey_registered: Cell<bool>,
}

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

/// The running app. Only valid after init, on the main thread.
pub fn app() -> Rc<App> {
    APP.with(|a| a.borrow().clone())
        .expect("app not initialised")
}

pub fn data_dir() -> PathBuf {
    // Lets a test instance keep its history apart from the real one.
    if let Some(dir) = std::env::var_os("LITENOTCH_DIR") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    PathBuf::from(home).join("Library/Application Support/LiteNotch")
}

pub fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

pub fn init(mtm: MainThreadMarker) -> Result<(), String> {
    settings::register();
    let dir = data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let store = Store::open(&dir).map_err(|e| format!("cannot open history database: {e}"))?;
    let app = Rc::new(App {
        mtm,
        store,
        cache: Cache::default(),
        clip: Monitor::new(),
        status: StatusItem::new(mtm),
        activities: Activities::default(),
        agents: Agents::new(),
        media: Media::default(),
        power: Power::default(),
        focus: Focus::load(),
        shelf: Shelf::default(),
        sound: Sound::default(),
        brightness: Brightness::default(),
        system: System::default(),
        presence: Presence::default(),
        notches: RefCell::new(Vec::new()),
        captures: Cell::new(0),
        screen_timer: RefCell::new(None),
        hotkey_registered: Cell::new(false),
    });
    APP.with(|a| *a.borrow_mut() = Some(app.clone()));
    app.prune();
    app.shelf.forget_removed();
    app.store
        .prune_tasks(now() - settings::retention_days() * 86_400.0);
    app.rebuild_notches();
    app.clip.sync();
    app.agents.refresh();
    app.focus.refresh();
    app.power.start();
    app.sound.start();
    app.brightness.watch();
    activity::watch_caps_lock();
    media::watch_players(mtm);
    presence::watch(mtm);
    app.hotkey_registered.set(hotkey::register(
        settings::hotkey_code(),
        settings::hotkey_modifiers(),
    ));
    watch_screens();
    Ok(())
}

fn watch_screens() {
    let block = RcBlock::new(|_: NonNull<NSNotification>| {
        // Several notifications arrive for one change, so the app waits for them to stop.
        let timer = after(0.6, || app().screens_changed());
        if let Some(old) = app().screen_timer.borrow_mut().replace(timer) {
            old.invalidate();
        }
    });
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidChangeScreenParametersNotification),
            None,
            None,
            &block,
        )
    };
    // The observation lasts for the life of the process.
    std::mem::forget(observer);
}

impl App {
    fn prune(&self) {
        let cutoff = now() - settings::retention_days() * 86_400.0;
        self.store.prune(settings::max_items(), cutoff);
        self.store.sweep_files(now());
    }

    /// Creates one notch window per screen, or only for the main screen.
    pub fn rebuild_notches(&self) {
        // The list is emptied first, because tearing a notch down can reach back into it.
        let old = std::mem::take(&mut *self.notches.borrow_mut());
        for old in old {
            old.teardown();
        }
        let screens = self.screens();
        let notches = screens.iter().map(|geom| Notch::new(self.mtm, *geom));
        *self.notches.borrow_mut() = notches.collect();
        self.activity_changed();
        self.check_full_screen();
    }

    /// The displays that get a notch, the main one first.
    fn screens(&self) -> Vec<Geom> {
        let count = if settings::get(Flag::AllDisplays) {
            usize::MAX
        } else {
            1
        };
        let screens = NSScreen::screens(self.mtm);
        screens.iter().take(count).map(|s| Geom::of(&s)).collect()
    }

    /// macOS also reports a change when only the brightness range of a display moved. A rebuild
    /// would then take an open panel away, along with what was being typed.
    fn screens_changed(&self) {
        let (notches, screens) = (self.notch_list(), self.screens());
        let fit = notches.iter().zip(&screens).all(|(n, geom)| n.fits(*geom));
        if !fit || notches.len() != screens.len() {
            self.rebuild_notches();
        }
        self.brightness.watch();
    }

    fn notch_list(&self) -> Vec<Rc<Notch>> {
        self.notches.borrow().clone()
    }

    pub fn is_panel_open(&self) -> bool {
        self.notches.borrow().iter().any(|n| n.is_open())
    }

    /// Whether a notch window may have the keyboard. AppKit offers it to a closed one when the panel
    /// on another display goes away, and to one that a drag lingers over. Both times it belongs to
    /// the app in front.
    pub fn takes_keys(&self, panel: &Panel) -> bool {
        let notches = self.notches.borrow();
        !notches.iter().any(|n| n.is_drag_held())
            && notches
                .iter()
                .any(|n| n.is_open() && std::ptr::eq(&*n.panel, panel))
    }

    /// The notch on the screen under the mouse pointer, or the first one.
    pub fn active_notch(&self) -> Option<Rc<Notch>> {
        let mouse = NSEvent::mouseLocation();
        let list = self.notch_list();
        list.iter()
            .find(|n| is_on_screen(n.geom.screen, mouse))
            .or(list.first())
            .cloned()
    }

    /// Called after the monitor stored a new copy, or moved an old one to the front.
    pub fn clipboard_changed(&self) {
        let n = self.captures.get() + 1;
        self.captures.set(n);
        if n.is_multiple_of(PRUNE_EVERY) {
            self.prune();
        }
        self.confirm_copy();
        for notch in self.notch_list() {
            notch.clipboard_changed();
        }
    }

    /// Says on the closed notch that something was copied.
    pub fn confirm_copy(&self) {
        if settings::get(Flag::CopyFeedback) {
            self.activities.flash(
                Activity::new("doc.on.clipboard.fill", Rgba::white(0.9), "Copied"),
                1.2,
            );
        }
    }

    pub fn activity_changed(&self) {
        for notch in self.notch_list() {
            notch.activity_changed();
        }
    }

    /// Runs the timers of the pages that are open on any display, and stops the others.
    pub fn sync_visible_pages(&self) {
        let notches = self.notch_list();
        let shown = |page: Page| notches.iter().any(|n| n.shows(page));
        self.media.set_visible(shown(Page::Media));
        self.agents.set_page_visible(shown(Page::Agents));
        self.focus.set_page_visible(shown(Page::Focus));
        self.system.set_visible(shown(Page::System));
    }

    pub fn agents_changed(&self) {
        for notch in self.notch_list() {
            notch.agents_changed();
        }
    }

    pub fn media_changed(&self) {
        for notch in self.notch_list() {
            notch.media_changed();
        }
    }

    pub fn focus_changed(&self) {
        for notch in self.notch_list() {
            notch.focus_changed();
        }
    }

    pub fn tasks_changed(&self) {
        for notch in self.notch_list() {
            notch.page_changed(Page::Focus);
        }
    }

    pub fn system_changed(&self) {
        for notch in self.notch_list() {
            notch.page_changed(Page::System);
        }
    }

    pub fn shelf_changed(&self) {
        for notch in self.notch_list() {
            notch.page_changed(Page::Shelf);
        }
    }

    /// The files on the shelf were looked for on the disk.
    pub fn shelf_looked(&self) {
        for notch in self.notch_list() {
            notch.shelf_looked();
        }
    }

    pub fn shelf_thumbnail_ready(&self, path: &str) {
        for notch in self.notch_list() {
            notch.shelf_thumbnail_ready(path);
        }
    }

    /// True while nobody can see the screen.
    pub fn is_away(&self) -> bool {
        self.presence.is_away()
    }

    /// Someone left the Mac or came back, or Low Power Mode changed. The timers follow.
    pub fn presence_changed(&self) {
        if self.is_away() {
            for notch in self.notch_list() {
                notch.close();
            }
        }
        self.clip.sync();
        self.agents.refresh();
        self.focus.refresh();
        if !self.is_away() {
            self.activities.someone_is_back();
            self.check_full_screen();
        }
    }

    /// Hides drawn notches on displays that show a full-screen app. A built-in display is left
    /// alone, because its camera housing covers the same place anyway.
    pub fn check_full_screen(&self) {
        let notches = self.notch_list();
        // The windows of a locked Mac say nothing about the apps. It is checked again afterwards.
        if self.is_away() || notches.iter().all(|n| n.geom.has_notch) {
            return;
        }
        if !settings::get(Flag::HideInFullScreen) {
            notches.iter().for_each(|n| n.set_aside(false));
            return;
        }
        // The first notch is always the one on the main display.
        let displays: Vec<_> = notches.iter().map(|n| n.geom.screen).collect();
        for (notch, covered) in notches.iter().zip(presence::full_screen(&displays)) {
            notch.set_aside(covered && !notch.geom.has_notch);
        }
    }

    pub fn settings_changed(&self) {
        self.clip.sync();
        // These two apply the switches that show or hide their indicators.
        self.agents.refresh();
        self.focus.refresh();
        for notch in self.notch_list() {
            notch.settings_changed();
        }
    }

    /// The keyboard shortcut opens the clipboard page with the search field focused, or closes the panel.
    pub fn hotkey_pressed(&self) {
        let Some(notch) = self.active_notch() else {
            return;
        };
        if notch.is_open() {
            notch.close();
        } else {
            notch.set_page(Page::Clipboard);
            notch.open(true);
        }
    }

    /// Handles a command sent by "lite-notch ctl".
    pub fn control(&self, command: &str) {
        // The rest of the line can be a path or a sentence, with spaces in it.
        let (command, rest) = command.split_once(' ').unwrap_or((command, ""));
        let rest = rest.trim();
        let Some(notch) = self.active_notch() else {
            return;
        };
        let page = |name: &str| match name {
            "clipboard" => Some(Page::Clipboard),
            "ai" | "agents" => Some(Page::Agents),
            "media" => Some(Page::Media),
            "shelf" => Some(Page::Shelf),
            "focus" => Some(Page::Focus),
            "system" => Some(Page::System),
            _ => None,
        };
        match command {
            // Any program can send a command, and these write a file or press keys.
            "snapshot" | "status" | "activate" if !settings::takes_developer_commands() => {}
            "open" => notch.open(true),
            "peek" => notch.open(false),
            "close" => self.notch_list().iter().for_each(|n| n.close()),
            "toggle" => self.hotkey_pressed(),
            // Builds the notch windows again, as after a display change.
            "reload" => self.rebuild_notches(),
            "pause" | "resume" => {
                settings::set(Flag::Paused, command == "pause");
                self.settings_changed();
            }
            "page" => {
                notch.set_page(page(rest).unwrap_or(Page::Clipboard));
                notch.open(false);
            }
            "snapshot" => {
                // The name of a page may follow the path.
                let (path, name) = rest.rsplit_once(' ').unwrap_or((rest, ""));
                let named = page(name);
                if let Some(page) = named {
                    notch.set_page(page);
                }
                notch.snapshot(if named.is_some() { path } else { rest });
            }
            // Does what the Return key does in the open panel: pastes or copies the selected clip.
            "activate" => notch.activate_clip(),
            // Rests as if the Mac was locked, until the panel opens.
            "rest" => self.presence.pretend_locked(),
            "shelf" if !rest.is_empty() => self.shelf.add(&[rest.to_string()]),
            "task" => {
                if self.store.add_task(rest, now()) {
                    self.tasks_changed();
                }
            }
            "focus" => match rest {
                "toggle" => self.focus.toggle(),
                "stop" => self.focus.stop(),
                "skip" => self.focus.skip(),
                _ => {}
            },
            // Writes what the running app is allowed to do, for checking permissions.
            "status" => {
                let counts = self.store.counts();
                let report = format!(
                    "clipboard access: {}\npaste keystroke allowed: {}\nkeyboard shortcut registered: {}\ncapture paused: {}\nitems: {} ({} pinned)\nshelf: {}\nnotch windows: {}\npanel open: {}\npanel has the keyboard: {}\nresting: {}\nagent sessions: {} (scanned {} times, last took {:.1} ms)\nplan limits: {}\nfocus timer: {:?}\nlive activity: {}\nbattery: {}\n",
                    crate::clipboard::access_name(),
                    crate::clipboard::can_paste(),
                    self.hotkey_registered.get(),
                    settings::get(Flag::Paused),
                    counts.all,
                    counts.pinned,
                    self.store.shelf().len(),
                    self.notches.borrow().len(),
                    notch.is_open(),
                    notch.panel.isKeyWindow(),
                    self.is_away(),
                    self.agents.sessions().len(),
                    self.agents.scans(),
                    self.agents.scan_ms(),
                    self.agents.accounts().len(),
                    self.focus.clock().run,
                    self.activities
                        .current()
                        .map_or("none".to_string(), |a| format!("{} {}", a.icon, a.label)),
                    crate::power::read().map_or("none".to_string(), |b| format!(
                        "{}% {}{} ({} change notices)",
                        b.percent,
                        if b.on_ac { "on charger" } else { "on battery" },
                        if b.charged { ", full" } else { "" },
                        self.power.notices()
                    )),
                );
                let _ = std::fs::write(rest, report);
            }
            // Shows a sample live activity, to check how the closed notch draws it.
            "demo" => {
                let sample = match rest {
                    "caps" => Activity::new("capslock.fill", Rgba::WHITE, "ON"),
                    "volume" => Activity::gauge("speaker.wave.2.fill", "62%", 0.62),
                    "brightness" => Activity::gauge("sun.max.fill", "75%", 0.75),
                    "headphones" => Activity::new("headphones", Rgba::WHITE, "AirPods Pro"),
                    "battery" => Activity::new("bolt.fill", GREEN, "82%"),
                    "low" => Activity::new("battery.25percent", activity::RED, "10%"),
                    "done" => Activity::new("checkmark.circle.fill", GREEN, "lite-notch"),
                    "waiting" => Activity::new("exclamationmark.bubble.fill", ORANGE, "1"),
                    "music" => {
                        Activity::new("music.note", Rgba(1.0, 0.33, 0.52, 1.0), "Blue in Green")
                    }
                    _ => Activity::new("doc.on.clipboard.fill", Rgba::white(0.9), "Copied"),
                };
                self.activities.flash(sample, 4.0);
            }
            "quit" => NSApplication::sharedApplication(self.mtm).terminate(None),
            _ => {}
        }
    }
}
