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
use crate::clipboard::Monitor;
use crate::draw::{Rgba, contains};
use crate::focus::Focus;
use crate::hotkey;
use crate::images::Cache;
use crate::media::{self, Media};
use crate::notch::{Notch, Page};
use crate::objc::after;
use crate::power::Power;
use crate::presence::{self, Presence};
use crate::settings::{self, Flag};
use crate::shelf::Shelf;
use crate::status::StatusItem;
use crate::store::Store;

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
        // Several notifications arrive for one change, so the rebuild waits for them to stop.
        let timer = after(0.6, || app().rebuild_notches());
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
        self.store.sweep_files();
    }

    /// Creates one notch window per screen, or only for the main screen.
    pub fn rebuild_notches(&self) {
        // The list is emptied first, because tearing a notch down can reach back into it.
        let old = std::mem::take(&mut *self.notches.borrow_mut());
        for old in old {
            old.teardown();
        }
        let mut notches = Vec::new();
        for (index, screen) in NSScreen::screens(self.mtm).iter().enumerate() {
            if index == 0 || settings::get(Flag::AllDisplays) {
                notches.push(Notch::new(self.mtm, &screen));
            }
        }
        *self.notches.borrow_mut() = notches;
        self.activity_changed();
        self.check_full_screen();
    }

    fn notch_list(&self) -> Vec<Rc<Notch>> {
        self.notches.borrow().clone()
    }

    pub fn is_panel_open(&self) -> bool {
        self.notches.borrow().iter().any(|n| n.is_open())
    }

    pub fn is_drag_held(&self) -> bool {
        self.notches.borrow().iter().any(|n| n.is_drag_held())
    }

    /// The notch on the screen under the mouse pointer, or the first one.
    pub fn active_notch(&self) -> Option<Rc<Notch>> {
        let mouse = NSEvent::mouseLocation();
        let list = self.notch_list();
        list.iter()
            .find(|n| contains(n.geom.screen, mouse))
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
        if settings::get(Flag::CopyFeedback) {
            self.activities.flash(
                Activity::new("doc.on.clipboard.fill", Rgba::white(0.9), "Copied"),
                1.2,
            );
        }
        for notch in self.notch_list() {
            notch.clipboard_changed();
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
        // Applies the switch that shows or hides the agent indicator.
        self.agents.refresh();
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
        let mut words = command.split_whitespace();
        // The rest of the line, for commands that take a path or a sentence.
        let rest = command.split_once(' ').map_or("", |(_, rest)| rest.trim());
        let Some(notch) = self.active_notch() else {
            return;
        };
        let page = |name: &str| match name {
            "ai" | "agents" => Page::Agents,
            "media" => Page::Media,
            "shelf" => Page::Shelf,
            "focus" => Page::Focus,
            _ => Page::Clipboard,
        };
        match words.next().unwrap_or("") {
            "open" => notch.open(true),
            "peek" => notch.open(false),
            "close" => self.notch_list().iter().for_each(|n| n.close()),
            "toggle" => self.hotkey_pressed(),
            // Builds the notch windows again, as after a display change.
            "reload" => self.rebuild_notches(),
            "pause" | "resume" => {
                settings::set(Flag::Paused, command.starts_with("pause"));
                self.settings_changed();
            }
            "page" => {
                notch.set_page(page(words.next().unwrap_or("")));
                notch.open(false);
            }
            "snapshot" => {
                let path = words.next().unwrap_or("/tmp/lite-notch.png");
                if let Some(name) = words.next() {
                    notch.set_page(page(name));
                }
                notch.snapshot(path);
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
                    "clipboard access: {}\npaste keystroke allowed: {}\nkeyboard shortcut registered: {}\ncapture paused: {}\nitems: {} ({} pinned)\nshelf: {}\nnotch windows: {}\npanel open: {}\nresting: {}\nagent sessions: {} (scanned {} times, last took {:.1} ms)\nplan limits: {}\nfocus timer: {:?}\nlive activity: {}\nbattery: {}\n",
                    crate::clipboard::access_name(),
                    crate::clipboard::can_paste(),
                    self.hotkey_registered.get(),
                    settings::get(Flag::Paused),
                    counts.all,
                    counts.pinned,
                    self.store.shelf().len(),
                    self.notches.borrow().len(),
                    notch.is_open(),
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
                let _ =
                    std::fs::write(words.next().unwrap_or("/tmp/lite-notch-status.txt"), report);
            }
            // Shows a sample live activity, to check how the closed notch draws it.
            "demo" => {
                let sample = match words.next().unwrap_or("") {
                    "caps" => Activity::new("capslock.fill", Rgba::WHITE, "ON"),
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
