//! The clipboard page: filter chips and a horizontal strip of cards.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSEvent, NSPasteboardWriting, NSScrollView, NSWorkspace};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSTimer, NSURL};

use crate::app::{app, now};
use crate::classify::{
    Kind, fmt_bytes, link_host, looks_like_code, parse_color, parse_query, rel_time, split_paths,
};
use crate::clipboard;
use crate::desk;
use crate::draw::{
    Rgba, Text, Weight, clipped, contains, draw_image, draw_image_fill, draw_symbol, fill_gradient,
    fill_rrect, intersects, rect, stroke_rrect,
};
use crate::menu::Menu;
use crate::notch::{BODY_H, Notch, OPEN_W};
use crate::objc::{Canvas, DragObject, Handler, after, ns, scroll_view};
use crate::settings::{self, Flag};
use crate::shelf::DRAG_SLOP;
use crate::store::{Counts, Item};

const CARD_W: f64 = 156.0;
const CARD_H: f64 = 112.0;
const GAP: f64 = 10.0;
const PAD: f64 = 12.0;
const CHIPS_H: f64 = 30.0;
/// Cards shown at once. Older clips are reached through search and the filter chips.
const MAX_CARDS: usize = 60;
/// How long a card says that it was copied.
const COPIED_SECONDS: f64 = 2.5;

/// The two buttons shown while macOS does not let the app read the clipboard.
const REQUEST_BUTTON: (f64, f64, f64, f64) = (OPEN_W / 2.0 - 158.0, 70.0, 150.0, 28.0);
const SETTINGS_BUTTON: (f64, f64, f64, f64) = (OPEN_W / 2.0 + 8.0, 70.0, 150.0, 28.0);

fn button_rect(b: (f64, f64, f64, f64)) -> NSRect {
    rect(b.0, b.1, b.2, b.3)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Filter {
    All,
    Pinned,
    Of(Kind),
}

const CHIPS: [(Filter, &str); 7] = [
    (Filter::All, "All"),
    (Filter::Pinned, "Pinned"),
    (Filter::Of(Kind::Text), "Text"),
    (Filter::Of(Kind::Link), "Links"),
    (Filter::Of(Kind::Image), "Images"),
    (Filter::Of(Kind::Color), "Colors"),
    (Filter::Of(Kind::Files), "Files"),
];

pub struct ClipPage {
    notch: Weak<Notch>,
    pub view: Retained<Canvas>,
    chips: Retained<Canvas>,
    scroll: Retained<NSScrollView>,
    cards: Retained<Canvas>,
    items: RefCell<Vec<Item>>,
    counts: Cell<Counts>,
    filter: Cell<Filter>,
    hover: Cell<Option<usize>>,
    selected: Cell<Option<usize>>,
    /// Card and place of the last mouse press, until it turns into a click or a drag.
    pressed: Cell<Option<(usize, NSPoint)>>,
    /// Item that was just copied without pasting, to confirm it on its card.
    copied: Cell<Option<i64>>,
    copied_timer: RefCell<Option<Retained<NSTimer>>>,
}

struct ChipsHandler(Weak<ClipPage>);
struct CardsHandler(Weak<ClipPage>);

impl Handler for ChipsHandler {
    fn draw(&self, _view: &Canvas, _dirty: NSRect) {
        if let Some(page) = self.0.upgrade() {
            page.draw_chips();
        }
    }

    fn mouse_down(&self, _view: &Canvas, p: NSPoint, _ev: &NSEvent) {
        if let Some(page) = self.0.upgrade()
            && let Some((filter, _, _)) = page
                .chip_rects()
                .into_iter()
                .find(|(_, _, r)| contains(*r, p))
        {
            page.filter.set(filter);
            page.reload();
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
            page.drag_out(index, view, ev);
        }
    }

    fn mouse_up(&self, _view: &Canvas, p: NSPoint, _ev: &NSEvent) {
        if let Some(page) = self.0.upgrade() {
            if !desk::may_read_pasteboard() {
                if contains(button_rect(REQUEST_BUTTON), p) {
                    clipboard::request_access();
                } else if contains(button_rect(SETTINGS_BUTTON), p) {
                    clipboard::open_access_settings();
                }
                return;
            }
            let pressed = page.pressed.take();
            if let Some(index) = page.card_at(p)
                && pressed.is_some_and(|(pressed, _)| pressed == index)
            {
                page.activate(index);
            }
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
            .is_some_and(|page| scroll_sideways(&page.scroll, ev))
    }

    // The panel gets out of the way once a card is dragged out of it.
    fn drag_moved(&self, _view: &Canvas) {
        if let Some(notch) = self.0.upgrade().and_then(|page| page.notch.upgrade()) {
            notch.close_if_pointer_left();
        }
    }

    fn drag_ended(&self, _view: &Canvas, _accepted: bool) {
        if let Some(notch) = self.0.upgrade().and_then(|page| page.notch.upgrade()) {
            notch.recheck_hover();
        }
    }
}

/// A mouse wheel only scrolls vertically, so its movement is applied to the horizontal strip.
/// Returns false for a trackpad, which scrolls sideways by itself.
pub fn scroll_sideways(scroll: &NSScrollView, ev: &NSEvent) -> bool {
    if ev.hasPreciseScrollingDeltas() || ev.scrollingDeltaY() == 0.0 {
        return false;
    }
    let clip = scroll.contentView();
    let visible = clip.documentVisibleRect();
    let width = scroll
        .documentView()
        .map_or(0.0, |view| view.frame().size.width);
    let max_x = (width - visible.size.width).max(0.0);
    let x = (visible.origin.x - ev.scrollingDeltaY() * 24.0).clamp(0.0, max_x);
    clip.scrollToPoint(NSPoint::new(x, 0.0));
    scroll.reflectScrolledClipView(&clip);
    true
}

impl ClipPage {
    pub fn new(mtm: MainThreadMarker, notch: &Rc<Notch>) -> Rc<ClipPage> {
        let view = Canvas::new(mtm, rect(0.0, notch.geom.strip_h(), OPEN_W, BODY_H));
        let chips = Canvas::new(mtm, rect(0.0, 0.0, OPEN_W, CHIPS_H));
        let cards = Canvas::new(mtm, rect(0.0, 0.0, OPEN_W, CARD_H + 4.0));
        cards.track_mouse();
        let frame = rect(0.0, CHIPS_H + 4.0, OPEN_W, CARD_H + 4.0);
        let scroll = scroll_view(mtm, frame, &cards, true);
        view.addSubview(&chips);
        view.addSubview(&scroll);

        let page = Rc::new(ClipPage {
            notch: Rc::downgrade(notch),
            view,
            chips,
            scroll,
            cards,
            items: RefCell::new(Vec::new()),
            counts: Cell::new(Counts::default()),
            filter: Cell::new(Filter::All),
            hover: Cell::new(None),
            selected: Cell::new(None),
            pressed: Cell::new(None),
            copied: Cell::new(None),
            copied_timer: RefCell::new(None),
        });
        page.chips
            .set_handler(Rc::new(ChipsHandler(Rc::downgrade(&page))));
        page.cards
            .set_handler(Rc::new(CardsHandler(Rc::downgrade(&page))));
        page
    }

    /// Reads the list again for the current search text and chip.
    pub fn reload(&self) {
        let Some(notch) = self.notch.upgrade() else {
            return;
        };
        let mut query = parse_query(&notch.search.stringValue().to_string());
        query.text = clipboard::fold(&query.text);
        match self.filter.get() {
            Filter::All => {}
            Filter::Pinned => query.pinned = true,
            Filter::Of(kind) => {
                if query.kinds.is_empty() {
                    query.kinds.push(kind);
                }
            }
        }
        let store = &app().store;
        // Without access the page shows how to grant it, in place of the cards.
        let items = if desk::may_read_pasteboard() {
            store.list(&query, MAX_CARDS)
        } else {
            Vec::new()
        };
        self.counts.set(store.counts());
        let width = (PAD * 2.0 + items.len() as f64 * (CARD_W + GAP) - GAP).max(OPEN_W);
        *self.items.borrow_mut() = items;
        self.hover.set(None);
        self.selected.set(None);
        // The card under a mouse button that is still down may be another one now.
        self.pressed.set(None);
        self.cards.setFrameSize(NSSize::new(width, CARD_H + 4.0));
        let clip = self.scroll.contentView();
        clip.scrollToPoint(NSPoint::new(0.0, 0.0));
        self.scroll.reflectScrolledClipView(&clip);
        self.cards.setNeedsDisplay(true);
        self.chips.setNeedsDisplay(true);
    }

    /// Reads the list again after it changed by itself, and stays with the selected card and at the
    /// place it was scrolled to.
    pub fn refresh(&self) {
        let selected = self.selected.get();
        let id = selected.and_then(|i| self.items.borrow().get(i).map(|item| item.id));
        let clip = self.scroll.contentView();
        let x = clip.documentVisibleRect().origin.x;
        self.reload();
        let place = |id: i64| self.items.borrow().iter().position(|item| item.id == id);
        self.selected.set(id.and_then(place));
        let max_x = self.cards.frame().size.width - OPEN_W;
        clip.scrollToPoint(NSPoint::new(x.clamp(0.0, max_x), 0.0));
        self.scroll.reflectScrolledClipView(&clip);
    }

    /// Takes the "Copied" mark off its card.
    pub fn forget_copied(&self) {
        self.copied.set(None);
        self.cards.setNeedsDisplay(true);
    }

    /// Forgets the "Copied" mark, when the panel closes.
    pub fn reset(&self) {
        self.copied.set(None);
        self.filter.set(Filter::All);
    }

    #[cfg(feature = "dev")]
    pub fn shows_copied(&self) -> bool {
        self.copied.get().is_some()
    }

    /// Lets go of the cards once the panel is hidden. A wide strip keeps a large drawing buffer.
    pub fn unload(&self) {
        self.items.borrow_mut().clear();
        self.cards.setFrameSize(NSSize::new(OPEN_W, CARD_H + 4.0));
    }

    fn card_rect(index: usize) -> NSRect {
        rect(PAD + index as f64 * (CARD_W + GAP), 2.0, CARD_W, CARD_H)
    }

    fn card_at(&self, p: NSPoint) -> Option<usize> {
        let index = ((p.x - PAD) / (CARD_W + GAP)).floor();
        if index < 0.0 {
            return None;
        }
        let index = index as usize;
        (index < self.items.borrow().len() && contains(Self::card_rect(index), p)).then_some(index)
    }

    fn redraw_card(&self, index: Option<usize>) {
        if let Some(index) = index {
            self.cards.setNeedsDisplayInRect(Self::card_rect(index));
        }
    }

    fn set_hover(&self, index: Option<usize>) {
        let old = self.hover.replace(index);
        if old != index {
            self.redraw_card(old);
            self.redraw_card(index);
        }
    }

    /// Moves the keyboard selection by one card and keeps it in view.
    pub fn move_selection(&self, forward: bool) {
        let count = self.items.borrow().len();
        if count == 0 {
            return;
        }
        let next = match (self.selected.get(), forward) {
            (None, _) => 0,
            (Some(i), true) => (i + 1).min(count - 1),
            (Some(i), false) => i.saturating_sub(1),
        };
        let old = self.selected.replace(Some(next));
        self.redraw_card(old);
        self.redraw_card(Some(next));
        let r = Self::card_rect(next);
        self.cards
            .scrollRectToVisible(rect(r.origin.x - PAD, 0.0, CARD_W + 2.0 * PAD, CARD_H));
    }

    /// Pastes the selected card, or the newest one when nothing is selected.
    pub fn activate_selected(&self) {
        if !self.items.borrow().is_empty() {
            self.activate(self.selected.get().unwrap_or(0));
        }
    }

    fn activate(&self, index: usize) {
        let Some(item) = self.items.borrow().get(index).cloned() else {
            return;
        };
        if settings::get(Flag::PasteOnClick) && clipboard::can_paste() {
            self.paste(&item);
        } else {
            self.copy(&item);
        }
    }

    fn paste(&self, item: &Item) {
        if clipboard::copy_item(item.id, item.kind)
            && let Some(notch) = self.notch.upgrade()
        {
            notch.dismiss_for_paste();
        }
    }

    fn copy(&self, item: &Item) {
        if !clipboard::copy_item(item.id, item.kind) {
            return;
        }
        // With the keyboard still here, the Command-V that comes next would paste into the search.
        if self.notch.upgrade().is_some_and(|n| n.return_keyboard()) {
            app().confirm_copy();
        } else {
            self.copied.set(Some(item.id));
            let notch = self.notch.clone();
            let timer = after(COPIED_SECONDS, move || {
                if let Some(notch) = notch.upgrade() {
                    notch.forget_copied();
                }
            });
            if let Some(old) = self.copied_timer.borrow_mut().replace(timer) {
                old.invalidate();
            }
            self.reload();
        }
    }

    fn toggle_pin(&self, item: &Item) {
        app().store.set_pinned(item.id, !item.pinned);
        self.refresh();
    }

    fn open_link(&self, item: &Item) {
        // The text of a card may be cut.
        let text = app().store.full_text(item.id).unwrap_or_default();
        let text = text.trim();
        let address = if text.contains("://") || text.starts_with("mailto:") {
            text.to_string()
        } else {
            format!("https://{text}")
        };
        if let Some(url) = NSURL::URLWithString(&ns(&address)) {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }

    fn reveal(&self, item: &Item) {
        clipboard::reveal(&split_paths(&item.text));
    }

    /// Drags a card into another app, as the text, link, picture or files it holds.
    fn drag_out(&self, index: usize, view: &Canvas, ev: &NSEvent) {
        let Some(item) = self.items.borrow().get(index).cloned() else {
            return;
        };
        let frame = Self::card_rect(index);
        let Some(picture) = view.picture(frame) else {
            return;
        };
        let store = &app().store;
        type Writer = Retained<ProtocolObject<dyn NSPasteboardWriting>>;
        let file = |path: &str| -> Writer {
            ProtocolObject::from_retained(NSURL::fileURLWithPath(&ns(path)))
        };
        let text = store.full_text(item.id).unwrap_or_default();
        let writers: Vec<Writer> = match item.kind {
            Kind::Image => store
                .image_to_drag(item.id, now())
                .map(|path| file(&path.to_string_lossy()))
                .into_iter()
                .collect(),
            Kind::Files => split_paths(&text).into_iter().map(file).collect(),
            Kind::Text | Kind::Link | Kind::Color => {
                vec![ProtocolObject::from_retained(ns(&text))]
            }
        };
        let objects = writers
            .into_iter()
            .map(|writer| DragObject {
                writer,
                picture: picture.clone(),
                frame,
            })
            .collect();
        view.drag_out(ev, objects);
    }

    fn delete(&self, item: &Item) {
        let store = &app().store;
        store.delete(item.id);
        if item.kind == Kind::Image {
            store.sweep_files(now());
        }
        self.refresh();
    }

    fn show_menu(self: &Rc<Self>, index: usize, view: &Canvas, ev: &NSEvent) {
        let Some(item) = self.items.borrow().get(index).cloned() else {
            return;
        };
        let old = self.selected.replace(Some(index));
        self.redraw_card(old);
        self.redraw_card(Some(index));

        let mut menu = Menu::new(view.mtm());
        let weak = Rc::downgrade(self);
        let bind = |f: fn(&ClipPage, &Item)| {
            let (weak, item) = (weak.clone(), item.clone());
            move || {
                if let Some(page) = weak.upgrade() {
                    f(&page, &item);
                }
            }
        };
        if clipboard::can_paste() {
            menu.item("Paste", bind(ClipPage::paste));
        }
        menu.item("Copy", bind(ClipPage::copy));
        menu.item(
            if item.pinned { "Unpin" } else { "Pin" },
            bind(ClipPage::toggle_pin),
        );
        match item.kind {
            Kind::Link => {
                menu.item("Open Link", bind(ClipPage::open_link));
            }
            Kind::Files => {
                menu.item("Reveal in Finder", bind(ClipPage::reveal));
            }
            _ => {}
        }
        menu.separator();
        menu.item("Delete", bind(ClipPage::delete));
        if let Some(notch) = self.notch.upgrade() {
            notch.show_menu(menu, |menu| menu.popup(ev, view));
        }
    }

    fn chip_rects(&self) -> Vec<(Filter, String, NSRect)> {
        let counts = self.counts.get();
        let style = Text::new(11.0, Rgba::WHITE).weight(Weight::Medium);
        let mut x = PAD;
        let mut out = Vec::new();
        for (filter, name) in CHIPS {
            let count = match filter {
                Filter::All => counts.all,
                Filter::Pinned => counts.pinned,
                Filter::Of(kind) => counts.by_kind[kind as usize],
            };
            // Empty categories are left out, except the one that is selected.
            if count == 0 && filter != Filter::All && filter != self.filter.get() {
                continue;
            }
            let label = format!("{name} {count}");
            let width = style.width(&label) + 20.0;
            out.push((filter, label, rect(x, 4.0, width, 22.0)));
            x += width + 6.0;
        }
        out
    }

    fn draw_chips(&self) {
        for (filter, label, r) in self.chip_rects() {
            let selected = filter == self.filter.get();
            let (fill, color) = if selected {
                (Rgba::white(0.94), Rgba::black(0.9))
            } else {
                (Rgba::white(0.09), Rgba::white(0.72))
            };
            fill_rrect(r, 11.0, fill);
            Text::new(11.0, color).weight(Weight::Medium).center().draw(
                &label,
                rect(r.origin.x, r.origin.y + 4.0, r.size.width, 15.0),
            );
        }
    }

    fn draw_cards(&self, dirty: NSRect) {
        if !desk::may_read_pasteboard() {
            self.draw_access_help();
            return;
        }
        let items = self.items.borrow();
        if items.is_empty() {
            self.draw_empty();
            return;
        }
        let now = now();
        for (index, item) in items.iter().enumerate() {
            let r = Self::card_rect(index);
            if !intersects(r, dirty) {
                continue;
            }
            self.draw_card(item, r, now);
            if self.selected.get() == Some(index) {
                stroke_rrect(r, 12.0, Rgba::white(0.95), 2.0);
            } else if self.hover.get() == Some(index) {
                stroke_rrect(r, 12.0, Rgba::white(0.4), 1.5);
            }
        }
    }

    fn draw_access_help(&self) {
        Text::new(13.0, Rgba::white(0.9))
            .weight(Weight::Semibold)
            .center()
            .draw(
                "LiteNotch needs permission to read the clipboard",
                rect(0.0, 12.0, OPEN_W, 18.0),
            );
        Text::new(11.5, Rgba::white(0.5)).center().draw(
            "In System Settings, open Privacy & Security, then Paste from Other Apps, and set LiteNotch to Allow.",
            rect(30.0, 36.0, OPEN_W - 60.0, 16.0),
        );
        for (button, label) in [
            (REQUEST_BUTTON, "Ask macOS Now"),
            (SETTINGS_BUTTON, "Open System Settings"),
        ] {
            let r = button_rect(button);
            fill_rrect(r, 8.0, Rgba::white(0.14));
            Text::new(11.5, Rgba::WHITE)
                .weight(Weight::Medium)
                .center()
                .draw(
                    label,
                    rect(r.origin.x, r.origin.y + 6.0, r.size.width, 16.0),
                );
        }
    }

    fn draw_empty(&self) {
        let Some(notch) = self.notch.upgrade() else {
            return;
        };
        let searching = !notch.search.stringValue().is_empty() || self.filter.get() != Filter::All;
        let (title, detail) = if searching {
            (
                "No matches",
                "Try another word, or a filter such as @image, @link or @file.",
            )
        } else if settings::get(Flag::Paused) {
            (
                "Capture is paused",
                "Press the play button above to record copies again.",
            )
        } else {
            (
                "Nothing copied yet",
                "Text, links, colours, images and files appear here as you copy them.",
            )
        };
        Text::new(13.0, Rgba::white(0.85))
            .weight(Weight::Semibold)
            .center()
            .draw(title, rect(0.0, 34.0, OPEN_W, 18.0));
        Text::new(11.5, Rgba::white(0.45))
            .center()
            .draw(detail, rect(40.0, 56.0, OPEN_W - 80.0, 16.0));
    }

    fn draw_card(&self, item: &Item, r: NSRect, now: f64) {
        let (x, y, w, h) = (r.origin.x, r.origin.y, r.size.width, r.size.height);
        // Colour of footer text. Light cards switch it to black.
        let mut ink = Rgba::WHITE;
        clipped(r, 12.0, || {
            fill_gradient(
                r,
                Rgba(0.175, 0.175, 0.195, 1.0),
                Rgba(0.105, 0.105, 0.12, 1.0),
            );
            match item.kind {
                Kind::Text => {
                    let preview = squeeze(&item.text);
                    let style = if looks_like_code(&item.text) {
                        Text::new(10.5, Rgba::white(0.9)).mono(true)
                    } else {
                        Text::new(11.5, Rgba::white(0.92)).weight(Weight::Medium)
                    };
                    style
                        .wrap()
                        .draw(&preview, rect(x + 10.0, y + 9.0, w - 20.0, h - 42.0));
                }
                Kind::Link => {
                    let text = item.text.trim();
                    let host = link_host(text);
                    draw_symbol(
                        "link",
                        10.5,
                        Rgba::white(0.6),
                        rect(x + 8.0, y + 9.0, 16.0, 16.0),
                    );
                    Text::new(12.0, Rgba::WHITE)
                        .weight(Weight::Semibold)
                        .draw(host, rect(x + 27.0, y + 9.0, w - 37.0, 16.0));
                    let rest = text.split_once(host).map_or("", |(_, after)| after);
                    Text::new(10.5, Rgba::white(0.5))
                        .wrap()
                        .draw(rest, rect(x + 10.0, y + 30.0, w - 20.0, h - 62.0));
                }
                Kind::Color => {
                    if let Some((red, green, blue, alpha)) = parse_color(&item.text) {
                        let color = Rgba(red, green, blue, alpha);
                        fill_rrect(r, 0.0, color);
                        if color.luma() * alpha > 0.62 {
                            ink = Rgba::BLACK;
                        }
                    }
                    Text::new(13.0, Rgba(ink.0, ink.1, ink.2, 0.92))
                        .weight(Weight::Bold)
                        .draw(item.text.trim(), rect(x + 10.0, y + 10.0, w - 20.0, 18.0));
                }
                Kind::Image => {
                    let thumb = app().cache.thumb(item.id, &app().store.thumb_path(item.id));
                    match thumb {
                        Some(image) => draw_image_fill(&image, r, 0.0),
                        None => {
                            draw_symbol("photo", 22.0, Rgba::white(0.3), rect(x, y, w, h - 24.0))
                        }
                    }
                    fill_gradient(
                        rect(x, y + h - 46.0, w, 46.0),
                        Rgba::black(0.0),
                        Rgba::black(0.72),
                    );
                }
                Kind::Files => {
                    let paths = split_paths(&item.text);
                    let first = paths.first().copied().unwrap_or("");
                    draw_image(
                        &app().cache.file_icon(first),
                        rect(x + 9.0, y + 9.0, 36.0, 36.0),
                        1.0,
                    );
                    let name = first.rsplit('/').next().unwrap_or(first);
                    let label = match paths.len() {
                        0 | 1 => name.to_string(),
                        n => format!("{name} and {} more", n - 1),
                    };
                    Text::new(11.0, Rgba::white(0.92))
                        .weight(Weight::Medium)
                        .wrap()
                        .draw(&label, rect(x + 51.0, y + 10.0, w - 60.0, 42.0));
                }
            }
            self.draw_footer(item, r, now, ink);
        });
        if item.pinned {
            fill_rrect(
                rect(x + w - 24.0, y + 6.0, 18.0, 18.0),
                9.0,
                Rgba::black(0.45),
            );
            draw_symbol(
                "pin.fill",
                8.5,
                Rgba(1.0, 0.8, 0.25, 1.0),
                rect(x + w - 24.0, y + 6.0, 18.0, 18.0),
            );
        }
    }

    fn draw_footer(&self, item: &Item, r: NSRect, now: f64, ink: Rgba) {
        let (x, w) = (r.origin.x, r.size.width);
        let base = r.origin.y + r.size.height - 24.0;
        let mut text_x = x + 10.0;
        if let Some(icon) = app().cache.app_icon(&item.app_id) {
            draw_image(&icon, rect(x + 9.0, base + 1.0, 14.0, 14.0), 1.0);
            text_x = x + 28.0;
        }
        let tint = |alpha: f64| Rgba(ink.0, ink.1, ink.2, alpha);
        let right = match item.kind {
            Kind::Text | Kind::Image | Kind::Files if item.bytes > 0 => {
                fmt_bytes(item.bytes as u64)
            }
            _ => String::new(),
        };
        let right_w = if right.is_empty() {
            0.0
        } else {
            Text::new(9.5, ink).width(&right) + 6.0
        };
        if self.copied.get() == Some(item.id) {
            Text::new(10.0, tint(0.95)).weight(Weight::Semibold).draw(
                "Copied",
                rect(text_x, base + 1.0, w - (text_x - x) - right_w - 8.0, 14.0),
            );
        } else {
            Text::new(10.0, tint(0.62)).weight(Weight::Medium).draw(
                &rel_time(now, item.ts),
                rect(text_x, base + 1.0, w - (text_x - x) - right_w - 8.0, 14.0),
            );
        }
        if !right.is_empty() {
            Text::new(9.5, tint(0.4)).right().draw(
                &right,
                rect(x + w - right_w - 8.0, base + 2.0, right_w, 13.0),
            );
        }
    }
}

/// Collapses runs of whitespace so a preview does not waste its few lines on blank ones.
fn squeeze(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(400));
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&line.replace('\t', "  "));
        if out.len() > 400 {
            break;
        }
    }
    out
}
