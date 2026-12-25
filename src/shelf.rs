//! The shelf: files kept close by dropping them on the notch, and the page that shows them.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, ProtocolObject};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSBorderType, NSEvent, NSFilePromiseReceiver,
    NSImage, NSPasteboard, NSScrollElasticity, NSScrollView, NSSharingService,
    NSSharingServiceNameSendViaAirDrop, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSBundle, NSData, NSDictionary, NSError, NSFileManager, NSOperationQueue, NSPoint,
    NSRect, NSSize, NSString, NSURL, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions,
};

use crate::app::{app, data_dir, now};
use crate::classify::fmt_bytes;
use crate::clipboard::{self, TYPE_FILE_URL, TYPE_PNG, TYPE_TIFF};
use crate::draw::{
    Rgba, Text, Weight, contains, draw_image, draw_symbol, fill_circle, fill_rrect, intersects,
    rect, rounded, stroke_rrect,
};
use crate::images;
use crate::menu::Menu;
use crate::notch::{BODY_H, Notch, OPEN_W};
use crate::objc::{Canvas, DragObject, Handler, Target, ns};
use crate::store::ShelfItem;

/// How far the pointer moves with the button down before a click becomes a drag.
pub const DRAG_SLOP: f64 = 4.0;

/// Types the notch accepts from a drag. Photos, Mail and browsers promise a file that they only
/// write once it is dropped.
pub fn accepted_types() -> Retained<NSArray<NSString>> {
    let mut types = vec![ns(TYPE_FILE_URL), ns(TYPE_PNG), ns(TYPE_TIFF)];
    types.extend(NSFilePromiseReceiver::readableDraggedTypes().iter());
    NSArray::from_retained_slice(&types)
}

pub fn can_take(pb: &NSPasteboard) -> bool {
    pb.availableTypeFromArray(&accepted_types()).is_some()
}

#[derive(Default)]
pub struct Shelf {
    /// Promised files that another app is still writing.
    receiving: Cell<usize>,
    /// What the last look at the disk said, by item.
    found: RefCell<HashMap<i64, Found>>,
    looking: Cell<bool>,
    /// The AirDrop window that was opened last, with its delegate.
    airdrop: RefCell<Option<(Retained<NSSharingService>, Retained<Target>)>>,
}

#[derive(PartialEq)]
struct Found {
    /// Where the file is now. None when it is gone.
    path: Option<String>,
    /// Size of a plain file, otherwise zero.
    bytes: u64,
}

impl Shelf {
    /// Keeps what was dropped. Returns false when there is nothing to keep.
    pub fn take(&self, pb: &NSPasteboard) -> bool {
        let paths = clipboard::file_paths(pb);
        if !paths.is_empty() {
            self.add(&paths);
            return true;
        }
        self.take_promises(pb) || self.take_image(pb)
    }

    /// Puts files at the front of the shelf. The files stay where they are, except temporary ones,
    /// which macOS would delete under the shelf.
    pub fn add(&self, paths: &[String]) {
        let store = &app().store;
        for path in paths {
            let kept = if is_temporary(path) {
                own_copy(path)
            } else {
                Some(path.clone())
            };
            if let Some(path) = kept
                && Path::new(&path).exists()
            {
                let bookmark = bookmark(&path).map(|data| data.to_vec());
                let path = known_spelling(path, &store.shelf());
                store.shelf_add(&path, bookmark.as_deref(), now());
            }
        }
        app().shelf_changed();
    }

    fn take_promises(&self, pb: &NSPasteboard) -> bool {
        let classes = NSArray::from_slice(&[NSFilePromiseReceiver::class()]);
        let Some(found) = (unsafe { pb.readObjectsForClasses_options(&classes, None) }) else {
            return false;
        };
        let receivers: Vec<Retained<NSFilePromiseReceiver>> = found
            .iter()
            .filter_map(|object| object.downcast().ok())
            .collect();
        let Some(folder) = (!receivers.is_empty()).then(new_folder).flatten() else {
            return false;
        };
        let folder = NSURL::fileURLWithPath(&ns(&folder.to_string_lossy()));
        // The app at the other end can take seconds, so this must not run on the main queue.
        let queue = NSOperationQueue::new();
        for receiver in receivers {
            // The names are not known yet, and asking for them now gives nil, which panics.
            self.receiving.set(self.receiving.get() + 1);
            let done = RcBlock::new(|url: NonNull<NSURL>, error: *mut NSError| {
                let path = unsafe { url.as_ref() }
                    .path()
                    .filter(|_| error.is_null())
                    .map(|path| path.to_string());
                DispatchQueue::main().exec_async(move || app().shelf.received(path));
            });
            unsafe {
                receiver.receivePromisedFilesAtDestination_options_operationQueue_reader(
                    &folder,
                    &NSDictionary::new(),
                    &queue,
                    &done,
                );
            }
        }
        true
    }

    fn received(&self, path: Option<String>) {
        self.receiving.set(self.receiving.get().saturating_sub(1));
        self.add(path.as_slice());
    }

    fn take_image(&self, pb: &NSPasteboard) -> bool {
        let png = pb.dataForType(&ns(TYPE_PNG)).or_else(|| {
            pb.dataForType(&ns(TYPE_TIFF))
                .and_then(|tiff| images::to_png(&tiff))
        });
        let Some(png) = png else {
            return false;
        };
        let path = own_file(OsStr::new("Image.png"), |path| {
            png.writeToFile_atomically(&ns(path), true)
        });
        self.add(path.as_slice());
        path.is_some()
    }

    /// The items with what is known about their files, and the total size.
    fn items(&self) -> (Vec<ShelfItem>, u64) {
        let found = self.found.borrow();
        let mut items = app().store.shelf();
        let mut bytes = 0;
        for item in &mut items {
            if let Some(found) = found.get(&item.id) {
                item.missing = found.path.is_none();
                bytes += found.bytes;
            }
        }
        (items, bytes)
    }

    /// Looks for the files on another thread, because a network disk that went away can block for
    /// a long time.
    fn look(&self) {
        if self.looking.replace(true) {
            return;
        }
        let store = &app().store;
        let files: Vec<(i64, String, Option<Vec<u8>>)> = store
            .shelf()
            .into_iter()
            .map(|item| (item.id, item.path, store.shelf_bookmark(item.id)))
            .collect();
        std::thread::spawn(move || {
            let seen = files
                .into_iter()
                .map(|(id, path, bookmark)| (id, look_for(path, bookmark.as_deref())))
                .collect();
            DispatchQueue::main().exec_async(move || app().shelf.looked(seen));
        });
    }

    fn looked(&self, seen: Vec<(i64, Look)>) {
        self.looking.set(false);
        let store = &app().store;
        let mut found = HashMap::new();
        for (id, look) in seen {
            if let Some(bookmark) = look.bookmark {
                store.shelf_set_bookmark(id, &bookmark);
            }
            found.insert(id, look.found);
        }
        let mut has_new = false;
        let items = store.shelf();
        for item in &items {
            match found.get(&item.id) {
                Some(Found {
                    path: Some(path), ..
                }) if *path != item.path => {
                    store.shelf_moved(item.id, &known_spelling(path.clone(), &items));
                }
                Some(_) => {}
                None => has_new = true,
            }
        }
        let changed = *self.found.borrow() != found;
        *self.found.borrow_mut() = found;
        if changed {
            app().shelf_looked();
        }
        // Something was dropped while the thread was looking.
        if has_new {
            self.look();
        }
    }

    /// Takes items off the shelf. They can be put back until the next removal.
    fn remove(&self, ids: &[i64]) {
        self.forget_removed();
        app().store.shelf_remove(ids, now());
        app().shelf_changed();
    }

    /// Lets go of removed items for good.
    pub fn forget_removed(&self) {
        for path in app().store.shelf_forget_removed() {
            discard_own(&path);
        }
    }
}

fn own_dir() -> PathBuf {
    data_dir().join("shelf")
}

/// A new folder for files that only the shelf has, so each keeps its own name.
fn new_folder() -> Option<PathBuf> {
    let stamp = (now() * 1000.0) as u64;
    let folder = (0..100)
        .map(|n| own_dir().join(format!("{stamp}-{n}")))
        .find(|folder| !folder.exists())?;
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

fn is_temporary(path: &str) -> bool {
    path.contains("/TemporaryItems/")
        || (path.contains("/var/folders/") && path.contains("/T/"))
        || (path.contains("/Library/Containers/") && path.contains("/Data/tmp/"))
}

/// Writes a file that only the shelf has. Returns its path, or None and leaves nothing behind.
fn own_file(name: &OsStr, write: impl FnOnce(&str) -> bool) -> Option<String> {
    let folder = new_folder()?;
    let path = folder.join(name).to_string_lossy().into_owned();
    if write(&path) {
        return Some(path);
    }
    let _ = std::fs::remove_dir(folder);
    None
}

fn own_copy(path: &str) -> Option<String> {
    // The file manager also copies folders and packages.
    own_file(Path::new(path).file_name()?, |to| {
        NSFileManager::defaultManager()
            .copyItemAtPath_toPath_error(&ns(path), &ns(to))
            .is_ok()
    })
}

/// The path as the shelf already has it. An accent can be one character or two, and the same file
/// arrives either way.
fn known_spelling(path: String, items: &[ShelfItem]) -> String {
    let composed = |path: &str| ns(path).precomposedStringWithCanonicalMapping();
    let known = (!path.is_ascii())
        .then(|| {
            let wanted = composed(&path);
            items.iter().find(|item| composed(&item.path) == wanted)
        })
        .flatten();
    known.map_or(path, |item| item.path.clone())
}

/// Moves a file that only the shelf had to the Trash. Files that belong to the person stay.
fn discard_own(path: &str) {
    let path = Path::new(path);
    let Some(folder) = path.parent().filter(|p| p.parent() == Some(&own_dir())) else {
        return;
    };
    let url = NSURL::fileURLWithPath(&ns(&path.to_string_lossy()));
    let _ = NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None);
    // Fails while a second file from the same drop is still in it, which is what it should do.
    let _ = std::fs::remove_dir(folder);
}

fn bookmark(path: &str) -> Option<Retained<NSData>> {
    NSURL::fileURLWithPath(&ns(path))
        .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions(0),
            None,
            None,
        )
        .ok()
}

/// Finds the file of a bookmark. The flag says that the bookmark describes an older file or place
/// and should be made again.
fn resolve(bookmark: &[u8]) -> Option<(String, bool)> {
    let options =
        NSURLBookmarkResolutionOptions::WithoutUI | NSURLBookmarkResolutionOptions::WithoutMounting;
    let mut stale = Bool::NO;
    let url = unsafe {
        NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
            &NSData::with_bytes(bookmark),
            options,
            None,
            &mut stale,
        )
    }
    .ok()?;
    let path = url.path()?.to_string();
    // A file in the Trash was deleted as far as the shelf is concerned. Other disks have their own.
    let deleted = path.contains("/.Trash/") || path.contains("/.Trashes/");
    (Path::new(&path).exists() && !deleted).then_some((path, stale.as_bool()))
}

/// Asks Quick Look for a picture of the file. The answer reaches the cache on the main thread.
fn request_thumbnail(path: &str, points: NSSize, scale: f64) {
    /// QLThumbnailGenerationRequestRepresentationTypeThumbnail, which leaves out plain file icons.
    const THUMBNAIL: usize = 1 << 2;
    // Loaded on first use, because most runs of the app never need it.
    let framework = "/System/Library/Frameworks/QuickLookThumbnailing.framework";
    if let Some(bundle) = NSBundle::bundleWithPath(&ns(framework)) {
        unsafe { bundle.load() };
    }
    let (Some(request), Some(generator)) = (
        AnyClass::get(c"QLThumbnailGenerationRequest"),
        AnyClass::get(c"QLThumbnailGenerator"),
    ) else {
        return;
    };
    let key = path.to_string();
    let done = RcBlock::new(move |found: *mut AnyObject, _error: *mut NSError| {
        let image: Option<Retained<NSImage>> =
            unsafe { found.as_ref() }.and_then(|found| unsafe { msg_send![found, NSImage] });
        let key = key.clone();
        let image = image.map(Handoff);
        DispatchQueue::main().exec_async(move || {
            // Taking the whole wrapper keeps the closure from capturing only the image inside.
            let image = image;
            app().cache.set_preview(&key, image.map(|image| image.0));
            app().shelf_thumbnail_ready(&key);
        });
    });
    let url = NSURL::fileURLWithPath(&ns(path));
    unsafe {
        let request: Retained<AnyObject> = msg_send![
            msg_send![request, alloc],
            initWithFileAtURL: &*url,
            size: points,
            scale: scale,
            representationTypes: THUMBNAIL,
        ];
        let generator: Retained<AnyObject> = msg_send![generator, sharedGenerator];
        let _: () = msg_send![
            &*generator,
            generateBestRepresentationForRequest: &*request,
            completionHandler: &*done,
        ];
    }
}

/// An image that one thread made and hands to the main thread.
struct Handoff(Retained<NSImage>);
// SAFETY: the thread that made the image keeps no reference to it.
unsafe impl Send for Handoff {}

/// What one look at the disk brought.
struct Look {
    found: Found,
    /// Takes the place of the stored bookmark, which no longer fits.
    bookmark: Option<Vec<u8>>,
}

/// Finds a file at its path, or wherever it was moved or renamed to.
fn look_for(path: String, stored: Option<&[u8]>) -> Look {
    objc2::rc::autoreleasepool(|_| {
        let resolved = stored.and_then(resolve);
        // Most programs save by putting a new file in the place of the old one. The bookmark still
        // means the old one then, and would not find the new one under another name.
        let fits = resolved.as_ref().is_some_and(|(_, stale)| !stale);
        let path = if Path::new(&path).exists() {
            Some(path)
        } else {
            resolved.map(|(path, _)| path)
        };
        let meta = path.as_ref().and_then(|path| std::fs::metadata(path).ok());
        let renewed = path.as_deref().filter(|_| !fits).and_then(bookmark);
        Look {
            found: Found {
                path,
                bytes: meta.filter(|m| m.is_file()).map_or(0, |m| m.len()),
            },
            bookmark: renewed.map(|data| data.to_vec()),
        }
    })
}

fn file_url(path: &str) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&ns(path))
}

const HEADER_H: f64 = 30.0;
const CARD_W: f64 = 96.0;
const CARD_H: f64 = 112.0;
const GAP: f64 = 8.0;
const PAD: f64 = 12.0;
/// Space for the picture on a card.
const PICTURE: NSSize = NSSize::new(76.0, 60.0);
/// How long the page offers to put removed items back.
const UNDO_SECONDS: f64 = 120.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Button {
    AirDrop,
    Copy,
    Clear,
    Undo,
}

pub struct ShelfPage {
    notch: Weak<Notch>,
    pub view: Retained<Canvas>,
    scroll: Retained<NSScrollView>,
    cards: Retained<Canvas>,
    items: RefCell<Vec<ShelfItem>>,
    bytes: Cell<u64>,
    can_undo: Cell<bool>,
    selected: RefCell<HashSet<i64>>,
    hover: Cell<Option<usize>>,
    /// Card and place of the last mouse press, until it turns into a click or a drag.
    pressed: Cell<Option<(usize, NSPoint)>>,
    menu: RefCell<Option<Menu>>,
}

struct PageHandler(Weak<ShelfPage>);
struct CardsHandler(Weak<ShelfPage>);

impl Handler for PageHandler {
    fn draw(&self, _view: &Canvas, _dirty: NSRect) {
        if let Some(page) = self.0.upgrade() {
            page.draw_header();
        }
    }

    fn mouse_up(&self, _view: &Canvas, p: NSPoint, _ev: &NSEvent) {
        if let Some(page) = self.0.upgrade()
            && let Some((button, _, _)) =
                page.buttons().into_iter().find(|(_, _, r)| contains(*r, p))
        {
            page.press(button);
        }
    }
}

impl Handler for CardsHandler {
    fn draw(&self, _view: &Canvas, dirty: NSRect) {
        if let Some(page) = self.0.upgrade() {
            page.draw_cards(dirty);
        }
    }

    fn mouse_down(&self, _view: &Canvas, p: NSPoint, _ev: &NSEvent) {
        if let Some(page) = self.0.upgrade() {
            page.pressed.set(page.card_at(p).map(|index| (index, p)));
        }
    }

    fn mouse_dragged(&self, view: &Canvas, p: NSPoint, ev: &NSEvent) {
        if let Some(page) = self.0.upgrade()
            && let Some((index, start)) = page.pressed.get()
            && (p.x - start.x).hypot(p.y - start.y) > DRAG_SLOP
        {
            page.pressed.set(None);
            page.drag_out(index, p, view, ev);
        }
    }

    fn mouse_up(&self, _view: &Canvas, p: NSPoint, ev: &NSEvent) {
        let Some(page) = self.0.upgrade() else { return };
        match (page.pressed.take(), page.card_at(p)) {
            (Some((pressed, _)), Some(index)) if pressed == index => {
                page.click(index, p, ev.clickCount());
            }
            (None, None) => {
                page.selected.borrow_mut().clear();
                page.redraw();
            }
            _ => {}
        }
    }

    fn right_down(&self, view: &Canvas, p: NSPoint, ev: &NSEvent) {
        if let Some(page) = self.0.upgrade()
            && let Some(index) = page.card_at(p)
        {
            page.show_menu(index, view, ev);
        }
    }

    fn mouse_moved(&self, _view: &Canvas, p: NSPoint) {
        if let Some(page) = self.0.upgrade() {
            page.set_hover(page.card_at(p));
        }
    }

    fn mouse_exited(&self, _view: &Canvas) {
        if let Some(page) = self.0.upgrade() {
            page.set_hover(None);
        }
    }

    fn scroll(&self, _view: &Canvas, ev: &NSEvent) -> bool {
        self.0
            .upgrade()
            .is_some_and(|page| crate::clip_page::scroll_sideways(&page.scroll, ev))
    }

    // The panel gets out of the way once a file is dragged out of it.
    fn drag_moved(&self, _view: &Canvas) {
        if let Some(notch) = self.0.upgrade().and_then(|page| page.notch.upgrade()) {
            notch.close_if_pointer_left();
        }
    }

    fn drag_ended(&self, _view: &Canvas, _accepted: bool) {
        // Whoever took the file may have moved it.
        app().shelf_changed();
        if let Some(notch) = self.0.upgrade().and_then(|page| page.notch.upgrade()) {
            notch.recheck_hover();
        }
    }
}

fn card_rect(index: usize) -> NSRect {
    rect(PAD + index as f64 * (CARD_W + GAP), 2.0, CARD_W, CARD_H)
}

fn remove_rect(index: usize) -> NSRect {
    let r = card_rect(index);
    rect(r.origin.x + CARD_W - 22.0, r.origin.y + 4.0, 18.0, 18.0)
}

/// The largest frame with the shape of the image that fits in the middle of r.
fn fit(size: NSSize, r: NSRect) -> NSRect {
    let scale = (r.size.width / size.width.max(1.0)).min(r.size.height / size.height.max(1.0));
    let (w, h) = (size.width * scale, size.height * scale);
    rect(
        r.origin.x + (r.size.width - w) / 2.0,
        r.origin.y + (r.size.height - h) / 2.0,
        w,
        h,
    )
}

impl ShelfPage {
    pub fn new(mtm: MainThreadMarker, notch: &Rc<Notch>) -> Rc<ShelfPage> {
        let view = Canvas::new(mtm, rect(0.0, notch.geom.strip_h(), OPEN_W, BODY_H));
        let scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            rect(0.0, HEADER_H + 4.0, OPEN_W, CARD_H + 4.0),
        );
        scroll.setDrawsBackground(false);
        scroll.setBorderType(NSBorderType::NoBorder);
        scroll.setHasHorizontalScroller(false);
        scroll.setHasVerticalScroller(false);
        scroll.setHorizontalScrollElasticity(NSScrollElasticity::Allowed);
        scroll.setVerticalScrollElasticity(NSScrollElasticity::None);
        let cards = Canvas::new(mtm, rect(0.0, 0.0, OPEN_W, CARD_H + 4.0));
        cards.track_mouse();
        scroll.setDocumentView(Some(&cards));
        view.addSubview(&scroll);
        view.setHidden(true);

        let page = Rc::new(ShelfPage {
            notch: Rc::downgrade(notch),
            view,
            scroll,
            cards,
            items: RefCell::new(Vec::new()),
            bytes: Cell::new(0),
            can_undo: Cell::new(false),
            selected: RefCell::new(HashSet::new()),
            hover: Cell::new(None),
            pressed: Cell::new(None),
            menu: RefCell::new(None),
        });
        page.view
            .set_handler(Rc::new(PageHandler(Rc::downgrade(&page))));
        page.cards
            .set_handler(Rc::new(CardsHandler(Rc::downgrade(&page))));
        page
    }

    /// Reads the shelf again and checks its files.
    pub fn reload(&self) {
        self.show();
        app().shelf.look();
    }

    /// Draws the shelf with what is known about its files.
    pub fn show(&self) {
        let (items, bytes) = app().shelf.items();
        self.bytes.set(bytes);
        self.can_undo
            .set(app().store.shelf_has_removed(now() - UNDO_SECONDS));
        self.selected
            .borrow_mut()
            .retain(|id| items.iter().any(|item| item.id == *id));
        let width = (PAD * 2.0 + items.len() as f64 * (CARD_W + GAP) - GAP).max(OPEN_W);
        *self.items.borrow_mut() = items;
        self.hover.set(None);
        self.cards.setFrameSize(NSSize::new(width, CARD_H + 4.0));
        self.redraw();
    }

    /// Lets go of the cards once the panel is hidden. A wide strip keeps a large drawing buffer.
    pub fn unload(&self) {
        self.items.borrow_mut().clear();
        self.selected.borrow_mut().clear();
        self.cards.setFrameSize(NSSize::new(OPEN_W, CARD_H + 4.0));
    }

    pub fn redraw(&self) {
        self.view.setNeedsDisplay(true);
        self.cards.setNeedsDisplay(true);
    }

    pub fn thumbnail_ready(&self, path: &str) {
        let index = self.items.borrow().iter().position(|i| i.path == path);
        if let Some(index) = index {
            self.cards.setNeedsDisplayInRect(card_rect(index));
        }
    }

    fn card_at(&self, p: NSPoint) -> Option<usize> {
        let count = self.items.borrow().len();
        (0..count).find(|index| contains(card_rect(*index), p))
    }

    fn set_hover(&self, index: Option<usize>) {
        let old = self.hover.replace(index);
        if old != index {
            for card in [old, index].into_iter().flatten() {
                self.cards.setNeedsDisplayInRect(card_rect(card));
            }
        }
    }

    // A click selects a card or lets it go, and a double click opens the file.
    fn click(&self, index: usize, p: NSPoint, count: isize) {
        let Some(item) = self.items.borrow().get(index).cloned() else {
            return;
        };
        if contains(remove_rect(index), p) {
            app().shelf.remove(&[item.id]);
            return;
        }
        let mut selected = self.selected.borrow_mut();
        if !selected.remove(&item.id) {
            selected.insert(item.id);
        }
        drop(selected);
        self.redraw();
        if count == 2 {
            self.open(&item);
        }
    }

    fn open(&self, item: &ShelfItem) {
        if item.missing {
            return;
        }
        NSWorkspace::sharedWorkspace().openURL(&file_url(&item.path));
        self.close_panel();
    }

    fn close_panel(&self) {
        if let Some(notch) = self.notch.upgrade() {
            notch.finish();
        }
    }

    /// Existing files among the selected cards, or among all of them when none is selected.
    fn chosen(&self) -> Vec<String> {
        let selected = self.selected.borrow();
        self.items
            .borrow()
            .iter()
            .filter(|item| !item.missing)
            .filter(|item| selected.is_empty() || selected.contains(&item.id))
            .map(|item| item.path.clone())
            .collect()
    }

    fn press(&self, button: Button) {
        match button {
            Button::AirDrop => self.airdrop(&self.chosen()),
            Button::Copy => clipboard::copy_files(&self.chosen()),
            Button::Clear => {
                let selected = self.selected.borrow().clone();
                let ids: Vec<i64> = self
                    .items
                    .borrow()
                    .iter()
                    .map(|item| item.id)
                    .filter(|id| selected.is_empty() || selected.contains(id))
                    .collect();
                app().shelf.remove(&ids);
            }
            Button::Undo => {
                app().store.shelf_restore_removed();
                app().shelf_changed();
            }
        }
    }

    fn airdrop(&self, paths: &[String]) {
        let urls: Vec<Retained<NSURL>> = paths.iter().map(|path| file_url(path)).collect();
        let urls = NSArray::from_retained_slice(&urls);
        // SAFETY: an array of NSURL is an array of objects.
        let items: &NSArray = unsafe { &*(Retained::as_ptr(&urls) as *const NSArray) };
        let service =
            NSSharingService::sharingServiceNamed(unsafe { NSSharingServiceNameSendViaAirDrop });
        if let Some(service) = service
            && unsafe { service.canPerformWithItems(Some(items)) }
        {
            self.close_panel();
            // The AirDrop window belongs to this app, which is otherwise never in front.
            let before = NSWorkspace::sharedWorkspace().frontmostApplication();
            let delegate = Target::new(app().mtm, move || {
                if let Some(before) = &before {
                    before.activateWithOptions(NSApplicationActivationOptions::empty());
                }
            });
            let _: () = unsafe { msg_send![&*service, setDelegate: &*delegate] };
            #[allow(deprecated)]
            NSApplication::sharedApplication(app().mtm).activateIgnoringOtherApps(true);
            unsafe { service.performWithItems(items) };
            // Neither the service nor its delegate lives on by itself.
            *app().shelf.airdrop.borrow_mut() = Some((service, delegate));
        }
    }

    fn drag_out(&self, index: usize, p: NSPoint, view: &Canvas, ev: &NSEvent) {
        let items = self.items.borrow();
        let Some(grabbed) = items.get(index).filter(|item| !item.missing) else {
            return;
        };
        let selected = self.selected.borrow();
        // Dragging a selected card takes the whole selection along.
        let paths: Vec<&str> = if selected.contains(&grabbed.id) {
            items
                .iter()
                .filter(|item| selected.contains(&item.id) && !item.missing)
                .map(|item| item.path.as_str())
                .collect()
        } else {
            vec![&grabbed.path]
        };
        let objects = paths
            .iter()
            .enumerate()
            .map(|(i, path)| {
                let picture = self.picture(path);
                let shift = i as f64 * 6.0;
                let frame = rect(p.x - 24.0 + shift, p.y - 24.0 + shift, 48.0, 48.0);
                DragObject {
                    writer: ProtocolObject::from_retained(file_url(path)),
                    frame: fit(picture.size(), frame),
                    picture,
                }
            })
            .collect();
        view.drag_out(ev, objects);
    }

    fn show_menu(self: &Rc<Self>, index: usize, view: &Canvas, ev: &NSEvent) {
        let Some(item) = self.items.borrow().get(index).cloned() else {
            return;
        };
        let mut menu = Menu::new(view.mtm());
        let weak = Rc::downgrade(self);
        let bind = |f: fn(&ShelfPage, &ShelfItem)| {
            let (weak, item) = (weak.clone(), item.clone());
            move || {
                if let Some(page) = weak.upgrade() {
                    f(&page, &item);
                }
            }
        };
        if !item.missing {
            menu.item("Open", bind(ShelfPage::open));
            menu.item(
                "Reveal in Finder",
                bind(|_, item| clipboard::reveal(std::slice::from_ref(&item.path))),
            );
            menu.item(
                "Copy",
                bind(|_, item| clipboard::copy_files(std::slice::from_ref(&item.path))),
            );
            menu.item(
                "Copy Path",
                bind(|_, item| clipboard::copy_text(&item.path)),
            );
            menu.item(
                "AirDrop\u{2026}",
                bind(|page, item| page.airdrop(std::slice::from_ref(&item.path))),
            );
            menu.separator();
        }
        menu.item(
            "Remove from Shelf",
            bind(|_, item| app().shelf.remove(&[item.id])),
        );
        match self.notch.upgrade() {
            Some(notch) => notch.track_menu(|| menu.popup(ev, view)),
            None => menu.popup(ev, view),
        }
        *self.menu.borrow_mut() = Some(menu);
    }

    /// The header buttons from left to right, set against the right edge.
    fn buttons(&self) -> Vec<(Button, &'static str, NSRect)> {
        let mut shown = Vec::new();
        if self.can_undo.get() {
            shown.push((Button::Undo, "Undo"));
        }
        if !self.items.borrow().is_empty() {
            let some = !self.selected.borrow().is_empty();
            shown.push((Button::AirDrop, "AirDrop"));
            shown.push((Button::Copy, "Copy"));
            shown.push((Button::Clear, if some { "Remove" } else { "Clear" }));
        }
        let style = Text::new(11.0, Rgba::WHITE).weight(Weight::Medium);
        let mut right = OPEN_W - PAD;
        let mut out: Vec<_> = shown
            .into_iter()
            .rev()
            .map(|(button, label)| {
                let width = style.width(label) + 20.0;
                right -= width;
                let r = rect(right, 4.0, width, 22.0);
                right -= 6.0;
                (button, label, r)
            })
            .collect();
        out.reverse();
        out
    }

    fn draw_header(&self) {
        let count = self.items.borrow().len();
        let selected = self.selected.borrow().len();
        let receiving = app().shelf.receiving.get();
        let mut parts = Vec::new();
        match count {
            0 => {}
            1 => parts.push("1 item".to_string()),
            n => parts.push(format!("{n} items")),
        }
        if selected > 0 {
            parts.push(format!("{selected} selected"));
        } else if self.bytes.get() > 0 {
            parts.push(fmt_bytes(self.bytes.get()));
        }
        if receiving > 0 {
            parts.push(format!("receiving {receiving}\u{2026}"));
        }
        Text::new(11.0, Rgba::white(0.45)).draw(
            &parts.join("  \u{00b7}  "),
            rect(PAD + 2.0, 8.0, 300.0, 15.0),
        );
        for (_, label, r) in self.buttons() {
            fill_rrect(r, 11.0, Rgba::white(0.09));
            Text::new(11.0, Rgba::white(0.8))
                .weight(Weight::Medium)
                .center()
                .draw(
                    label,
                    rect(r.origin.x, r.origin.y + 4.0, r.size.width, 15.0),
                );
        }
    }

    /// Quick Look's picture of the file once it has arrived, and its Finder icon until then.
    fn picture(&self, path: &str) -> Retained<NSImage> {
        let cache = &app().cache;
        if let Some(known) = cache.preview(path) {
            return known.unwrap_or_else(|| cache.file_icon(path));
        }
        // Marks it as asked for, so that drawing again does not ask again.
        cache.set_preview(path, None);
        let scale = self.view.window().map_or(2.0, |w| w.backingScaleFactor());
        request_thumbnail(path, PICTURE, scale);
        cache.file_icon(path)
    }

    fn draw_cards(&self, dirty: NSRect) {
        let held = self.notch.upgrade().is_some_and(|n| n.is_drag_held());
        let items = self.items.borrow();
        if items.is_empty() {
            draw_drop_area(held);
            return;
        }
        let selected = self.selected.borrow();
        for (index, item) in items.iter().enumerate() {
            let r = card_rect(index);
            if !intersects(r, dirty) {
                continue;
            }
            let hovered = self.hover.get() == Some(index);
            let chosen = selected.contains(&item.id);
            fill_rrect(
                r,
                12.0,
                Rgba::white(if hovered || chosen { 0.14 } else { 0.08 }),
            );
            let area = rect(
                r.origin.x + (CARD_W - PICTURE.width) / 2.0,
                r.origin.y + 10.0,
                PICTURE.width,
                PICTURE.height,
            );
            if item.missing {
                draw_symbol("questionmark.folder", 24.0, Rgba::white(0.35), area);
            } else {
                let picture = self.picture(&item.path);
                draw_image(&picture, fit(picture.size(), area), 1.0);
            }
            let name = Path::new(&item.path)
                .file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default();
            let ink = Rgba::white(if item.missing { 0.4 } else { 0.9 });
            Text::new(10.5, ink)
                .weight(Weight::Medium)
                .center()
                .wrap()
                .draw(
                    &name,
                    rect(r.origin.x + 6.0, r.origin.y + 77.0, CARD_W - 12.0, 28.0),
                );
            if chosen {
                stroke_rrect(r, 12.0, Rgba::white(0.95), 2.0);
            }
            if hovered {
                let x = remove_rect(index);
                fill_circle(
                    NSPoint::new(x.origin.x + 9.0, x.origin.y + 9.0),
                    8.5,
                    Rgba::black(0.7),
                );
                draw_symbol("xmark", 8.0, Rgba::WHITE, x);
            }
        }
        if held {
            let visible = self.scroll.contentView().documentVisibleRect();
            stroke_rrect(
                rect(visible.origin.x + 4.0, 0.0, OPEN_W - 8.0, CARD_H + 4.0),
                14.0,
                Rgba::white(0.8),
                2.0,
            );
        }
    }
}

fn draw_drop_area(held: bool) {
    let r = rect(PAD, 2.0, OPEN_W - 2.0 * PAD, CARD_H);
    let alpha = if held { 0.9 } else { 0.18 };
    if held {
        fill_rrect(r, 14.0, Rgba::white(0.07));
    }
    let path = rounded(r, 14.0);
    path.setLineWidth(1.5);
    unsafe { path.setLineDash_count_phase([6.0, 5.0].as_ptr(), 2, 0.0) };
    Rgba::white(alpha).ns().setStroke();
    path.stroke();
    draw_symbol(
        "tray.and.arrow.down",
        20.0,
        Rgba::white(if held { 0.95 } else { 0.4 }),
        rect(0.0, 22.0, OPEN_W, 26.0),
    );
    Text::new(13.0, Rgba::white(0.85))
        .weight(Weight::Semibold)
        .center()
        .draw(
            if held {
                "Drop to keep here"
            } else {
                "Drop files here"
            },
            rect(0.0, 54.0, OPEN_W, 18.0),
        );
    Text::new(11.5, Rgba::white(0.45)).center().draw(
        "Drag files onto the notch, then drag them out where you need them.",
        rect(40.0, 75.0, OPEN_W - 80.0, 16.0),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_only_files_that_macos_would_delete() {
        assert!(is_temporary(
            "/private/var/folders/ab/cd/T/com.apple.Photos/IMG.heic"
        ));
        assert!(is_temporary(
            "/Users/man/Library/TemporaryItems/shot/Screenshot.png"
        ));
        assert!(is_temporary(
            "/Users/man/Library/Containers/com.example.app/Data/tmp/export.pdf"
        ));
        assert!(!is_temporary(
            "/Users/man/Library/Containers/com.example.app/Data/Documents/export.pdf"
        ));
        assert!(!is_temporary("/Users/man/Desktop/report.pdf"));
        assert!(!is_temporary("/tmp/build.log"));
    }

    /// A folder with one file in it, the path of that file, and its bookmark.
    fn file_in(name: &str) -> (PathBuf, String, Vec<u8>) {
        let name = format!("lite-notch-shelf-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.txt").to_string_lossy().into_owned();
        std::fs::write(&path, "x").unwrap();
        let mark = bookmark(&path).unwrap().to_vec();
        (dir, path, mark)
    }

    #[test]
    fn follows_a_renamed_file() {
        let (dir, old, mark) = file_in("renamed");
        std::fs::rename(&old, dir.join("new.txt")).unwrap();
        let found = look_for(old.clone(), Some(&mark)).found.path.unwrap();
        assert!(found.ends_with("/new.txt"), "{found}");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(look_for(old, Some(&mark)).found.path, None);
    }

    #[test]
    fn follows_a_file_that_was_saved_before_it_was_renamed() {
        let (dir, old, mark) = file_in("saved");
        assert!(look_for(old.clone(), Some(&mark)).bookmark.is_none());
        // Editors write a new file and put it in the place of the old one.
        std::fs::write(dir.join("draft"), "xy").unwrap();
        std::fs::rename(dir.join("draft"), &old).unwrap();
        let look = look_for(old.clone(), Some(&mark));
        assert_eq!(
            (look.found.path.as_ref(), look.found.bytes),
            (Some(&old), 2)
        );
        let mark = look.bookmark.unwrap();
        std::fs::rename(&old, dir.join("new.txt")).unwrap();
        let found = look_for(old, Some(&mark)).found.path.unwrap();
        assert!(found.ends_with("/new.txt"), "{found}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_in_the_trash_of_another_disk_is_gone() {
        let (dir, old, mark) = file_in("trash");
        let trash = dir.join(".Trashes/501");
        std::fs::create_dir_all(&trash).unwrap();
        std::fs::rename(&old, trash.join("old.txt")).unwrap();
        assert_eq!(look_for(old, Some(&mark)).found.path, None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_name_with_accents_is_the_same_file_in_both_spellings() {
        let item = |path: &str| ShelfItem {
            id: 1,
            path: path.to_string(),
            missing: false,
        };
        let (composed, apart) = ("/a/\u{e0}.txt", "/a/a\u{300}.txt");
        let known = |path: &str, items: &[ShelfItem]| known_spelling(path.to_string(), items);
        assert_eq!(known(composed, &[item("/b"), item(apart)]), apart);
        assert_eq!(known(apart, &[item(composed)]), composed);
        assert_eq!(known(composed, &[item("/a/a.txt")]), composed);
    }

    #[test]
    fn fits_pictures_without_stretching() {
        let r = fit(NSSize::new(400.0, 100.0), rect(10.0, 10.0, 76.0, 60.0));
        assert_eq!((r.size.width, r.size.height), (76.0, 19.0));
        assert_eq!((r.origin.x, r.origin.y), (10.0, 30.5));
    }
}
