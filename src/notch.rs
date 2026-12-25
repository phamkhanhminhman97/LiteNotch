//! One notch window per screen: the black shape, its open and closed states, and the top bar.

use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, Message, msg_send, sel};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSAppearance, NSAppearanceCustomization,
    NSAppearanceNameDarkAqua, NSBezierPath, NSColor, NSCompositingOperation, NSEvent,
    NSFocusRingType, NSFont, NSScreen, NSTextField, NSView, NSWindowAnimationBehavior,
    NSWindowCollectionBehavior, NSWindowDidBecomeKeyNotification, NSWindowDidResignKeyNotification,
};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGMutablePath, CGPath};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSPoint, NSRect, NSTimer};
use objc2_quartz_core::{
    CABasicAnimation, CAMediaTiming, CAMediaTimingFunction, CAShapeLayer, CATransaction,
};

use crate::activity::LABEL;
use crate::agents::AgentsPage;
use crate::app::app;
use crate::clip_page::ClipPage;
use crate::clipboard;
use crate::draw::{Rgba, Text, contains, draw_symbol, fill_rrect, rect};
use crate::images;
use crate::media::MediaPage;
use crate::menu::Menu;
use crate::objc::{Canvas, Handler, Panel, Target, after, ns};
use crate::settings::{self, Flag};
use crate::status;

/// Width of the concave corner on each side of the shape, where it meets the screen edge.
pub const EAR: f64 = 8.0;
pub const OPEN_W: f64 = 700.0;
/// Height of the page area under the top bar.
pub const BODY_H: f64 = 162.0;
const RADIUS_CLOSED: f64 = 8.0;
const RADIUS_OPEN: f64 = 22.0;
/// Sits above the menu bar (24) and status items (25).
const WINDOW_LEVEL: isize = 27;
/// Width a live activity adds left of the closed notch for its icon.
const ICON_SLOT: f64 = 32.0;
const EASE_OUT: [f32; 4] = [0.2, 0.9, 0.25, 1.0];
const EASE_IN_OUT: [f32; 4] = [0.4, 0.0, 0.2, 1.0];
const KEY_ESCAPE: u16 = 53;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Clipboard,
    Agents,
    Media,
}

const PAGES: [(Page, &str); 3] = [
    (Page::Clipboard, "doc.on.clipboard"),
    (Page::Agents, "sparkles"),
    (Page::Media, "music.note"),
];

#[derive(Clone, Copy, Debug)]
pub struct Geom {
    /// Screen frame in global coordinates, origin at the bottom left.
    pub screen: NSRect,
    pub notch_w: f64,
    pub notch_h: f64,
    pub has_notch: bool,
}

impl Geom {
    pub fn of(screen: &NSScreen) -> Geom {
        let frame = screen.frame();
        let top = screen.safeAreaInsets().top;
        let (left, right) = (
            screen.auxiliaryTopLeftArea(),
            screen.auxiliaryTopRightArea(),
        );
        if top > 0.0 && left.size.width > 0.0 && right.size.width > 0.0 {
            let notch_w = frame.size.width - left.size.width - right.size.width;
            Geom {
                screen: frame,
                notch_w,
                notch_h: top,
                has_notch: true,
            }
        } else {
            Geom {
                screen: frame,
                notch_w: 184.0,
                notch_h: 30.0,
                has_notch: false,
            }
        }
    }

    /// Height of the top bar of the open panel. The physical notch sits in its middle.
    pub fn strip_h(&self) -> f64 {
        self.notch_h.max(34.0)
    }

    pub fn open_h(&self) -> f64 {
        self.strip_h() + BODY_H
    }

    fn stage_w(&self) -> f64 {
        OPEN_W + 2.0 * EAR
    }

    // A window of this size hanging from the top centre of the screen.
    fn frame(&self, width: f64, height: f64) -> NSRect {
        let cx = self.screen.origin.x + self.screen.size.width / 2.0;
        let top = self.screen.origin.y + self.screen.size.height;
        rect(cx - width / 2.0, top - height, width, height)
    }

    fn open_frame(&self) -> NSRect {
        self.frame(self.stage_w(), self.open_h())
    }

    fn closed_frame(&self, slots: (f64, f64)) -> NSRect {
        self.frame(
            self.notch_w + 2.0 * slots.0.max(slots.1) + 2.0 * EAR,
            self.notch_h,
        )
    }
}

/// Outline of the shape in stage layer coordinates (origin bottom left). The body hangs from the
/// top edge between left and right. Every outline has the same segments, so one animates into another.
fn shape_path(
    stage_h: f64,
    left: f64,
    right: f64,
    body_h: f64,
    r: f64,
) -> CFRetained<CGMutablePath> {
    const K: f64 = 0.5523;
    let (top, bottom) = (stage_h, stage_h - body_h);
    let e = EAR;
    let path = CGMutablePath::new();
    let p = Some(&*path);
    let m = std::ptr::null();
    unsafe {
        CGMutablePath::move_to_point(p, m, left - e, top);
        CGMutablePath::add_line_to_point(p, m, right + e, top);
        CGMutablePath::add_curve_to_point(
            p,
            m,
            right + e - K * e,
            top,
            right,
            top - e + K * e,
            right,
            top - e,
        );
        CGMutablePath::add_line_to_point(p, m, right, bottom + r);
        CGMutablePath::add_curve_to_point(
            p,
            m,
            right,
            bottom + r - K * r,
            right - r + K * r,
            bottom,
            right - r,
            bottom,
        );
        CGMutablePath::add_line_to_point(p, m, left + r, bottom);
        CGMutablePath::add_curve_to_point(
            p,
            m,
            left + r - K * r,
            bottom,
            left,
            bottom + r - K * r,
            left,
            bottom + r,
        );
        CGMutablePath::add_line_to_point(p, m, left, top - e);
        CGMutablePath::add_curve_to_point(
            p,
            m,
            left,
            top - e + K * e,
            left - e + K * e,
            top,
            left - e,
            top,
        );
    }
    CGMutablePath::close_subpath(p);
    path
}

fn path_object(path: &CGPath) -> &AnyObject {
    // SAFETY: CGPath is a CoreFoundation object, which Core Animation accepts as an id.
    unsafe { &*(path as *const CGPath as *const AnyObject) }
}

struct Bar {
    tabs: [NSRect; 3],
    search: NSRect,
    count: NSRect,
    pause: NSRect,
    more: NSRect,
}

struct Pages {
    clip: Rc<ClipPage>,
    agents: Rc<AgentsPage>,
    media: MediaPage,
}

pub struct Notch {
    pub mtm: MainThreadMarker,
    pub geom: Geom,
    pub panel: Retained<Panel>,
    root: Retained<Canvas>,
    stage: Retained<NSView>,
    mask: Retained<CAShapeLayer>,
    closed: Retained<Canvas>,
    open: Retained<Canvas>,
    pub search: Retained<NSTextField>,
    search_delegate: OnceCell<Retained<Target>>,
    pages: OnceCell<Pages>,
    observers: RefCell<Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>>,
    is_open: Cell<bool>,
    /// Opened from the keyboard or holding focus. A sticky panel ignores the pointer leaving.
    sticky: Cell<bool>,
    page: Cell<Page>,
    generation: Cell<u32>,
    pending: RefCell<Option<Retained<NSTimer>>>,
    /// Width added left and right of the closed notch by the current live activity.
    slots: Cell<(f64, f64)>,
    menu: RefCell<Option<Menu>>,
    menu_open: Cell<bool>,
}

struct RootHandler(Weak<Notch>);
struct ClosedHandler(Weak<Notch>);
struct OpenHandler(Weak<Notch>);

impl Handler for RootHandler {
    fn mouse_entered(&self, _view: &Canvas) {
        if let Some(n) = self.0.upgrade() {
            n.hover(true);
        }
    }

    fn mouse_exited(&self, _view: &Canvas) {
        if let Some(n) = self.0.upgrade() {
            n.hover(false);
        }
    }
}

impl Handler for ClosedHandler {
    fn draw(&self, _view: &Canvas, _dirty: NSRect) {
        if let Some(n) = self.0.upgrade() {
            n.draw_activity();
        }
    }

    fn mouse_down(&self, _view: &Canvas, _p: NSPoint, _ev: &NSEvent) {
        if let Some(n) = self.0.upgrade() {
            n.open(false);
        }
    }
}

impl Handler for OpenHandler {
    fn draw(&self, _view: &Canvas, _dirty: NSRect) {
        if let Some(n) = self.0.upgrade() {
            n.draw_bar();
        }
    }

    fn mouse_down(&self, _view: &Canvas, p: NSPoint, _ev: &NSEvent) {
        if let Some(n) = self.0.upgrade() {
            n.bar_click(p);
        }
    }

    fn accepts_keys(&self) -> bool {
        true
    }

    // Reached on the pages without a search field, which otherwise handles the keys.
    fn key_down(&self, _view: &Canvas, ev: &NSEvent) -> bool {
        match self.0.upgrade() {
            Some(n) if ev.keyCode() == KEY_ESCAPE => {
                n.close();
                true
            }
            _ => false,
        }
    }
}

impl Notch {
    pub fn new(mtm: MainThreadMarker, screen: &NSScreen) -> Rc<Notch> {
        let geom = Geom::of(screen);
        let (stage_w, stage_h) = (geom.stage_w(), geom.open_h());

        let panel = Panel::new(mtm, geom.closed_frame((0.0, 0.0)));
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setLevel(WINDOW_LEVEL);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        panel.setHidesOnDeactivate(false);
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setMovable(false);
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        panel.setAppearance(
            NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref(),
        );
        unsafe { panel.setReleasedWhenClosed(false) };

        let root = Canvas::new(mtm, rect(0.0, 0.0, 10.0, 10.0));
        root.track_mouse();
        panel.setContentView(Some(&root));

        let stage = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, stage_w, stage_h));
        stage.setWantsLayer(true);
        let mask = CAShapeLayer::new();
        mask.setFrame(rect(0.0, 0.0, stage_w, stage_h));
        if let Some(layer) = stage.layer() {
            layer.setBackgroundColor(Some(&NSColor::blackColor().CGColor()));
            unsafe { layer.setMask(Some(&mask)) };
        }
        root.addSubview(&stage);

        // Stage coordinates start at the bottom left, so this strip sits at the top of the stage.
        let closed = Canvas::new(
            mtm,
            rect(0.0, stage_h - geom.notch_h, stage_w, geom.notch_h),
        );
        stage.addSubview(&closed);
        let open = Canvas::new(mtm, rect(EAR, 0.0, OPEN_W, stage_h));
        open.setHidden(true);
        open.setAlphaValue(0.0);
        stage.addSubview(&open);

        let search =
            NSTextField::initWithFrame(NSTextField::alloc(mtm), rect(0.0, 0.0, 10.0, 10.0));
        search.setBezeled(false);
        search.setBordered(false);
        search.setDrawsBackground(false);
        search.setFocusRingType(NSFocusRingType::None);
        search.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        search.setTextColor(Some(&NSColor::whiteColor()));
        search.setPlaceholderString(Some(&ns("Search")));
        search.setUsesSingleLineMode(true);
        open.addSubview(&search);

        let notch = Rc::new(Notch {
            mtm,
            geom,
            panel,
            root,
            stage,
            mask,
            closed,
            open,
            search,
            search_delegate: OnceCell::new(),
            pages: OnceCell::new(),
            observers: RefCell::new(Vec::new()),
            is_open: Cell::new(false),
            sticky: Cell::new(false),
            page: Cell::new(Page::Clipboard),
            generation: Cell::new(0),
            pending: RefCell::new(None),
            slots: Cell::new((0.0, 0.0)),
            menu: RefCell::new(None),
            menu_open: Cell::new(false),
        });
        notch
            .root
            .set_handler(Rc::new(RootHandler(Rc::downgrade(&notch))));
        notch
            .closed
            .set_handler(Rc::new(ClosedHandler(Rc::downgrade(&notch))));
        notch
            .open
            .set_handler(Rc::new(OpenHandler(Rc::downgrade(&notch))));

        let pages = Pages {
            clip: ClipPage::new(mtm, &notch),
            agents: AgentsPage::new(mtm, &notch),
            media: MediaPage::new(mtm, &notch),
        };
        notch.open.addSubview(&pages.clip.view);
        notch.open.addSubview(&pages.agents.view);
        notch.open.addSubview(&pages.media.view);
        let _ = notch.pages.set(pages);

        notch.search.setFrame(notch.search_field_frame());
        notch.wire_search();
        notch.observe_key_status();
        notch.mask.setPath(Some(&notch.target_shape()));
        notch.set_window(notch.target_frame());
        notch.panel.orderFrontRegardless();
        notch
    }

    pub fn teardown(&self) {
        self.cancel_pending();
        let center = NSNotificationCenter::defaultCenter();
        for observer in self.observers.borrow_mut().drain(..) {
            unsafe { center.removeObserver(&*(Retained::as_ptr(&observer) as *const AnyObject)) };
        }
        self.panel.orderOut(None);
        // An open page keeps a timer running, and nothing else would stop it.
        if self.is_open.replace(false) {
            app().media.set_visible(false);
            app().agents.set_page_visible(false);
        }
    }

    pub fn is_open(&self) -> bool {
        self.is_open.get()
    }

    fn wire_search(self: &Rc<Self>) {
        let (on_change, on_command) = (Rc::downgrade(self), Rc::downgrade(self));
        let delegate = Target::text_delegate(
            self.mtm,
            move || {
                if let Some(n) = on_change.upgrade() {
                    n.search_changed();
                }
            },
            move |selector| {
                on_command
                    .upgrade()
                    .is_some_and(|n| n.search_command(selector))
            },
        );
        let _: () = unsafe { msg_send![&*self.search, setDelegate: &*delegate] };
        let _ = self.search_delegate.set(delegate);
    }

    fn observe_key_status(self: &Rc<Self>) {
        let center = NSNotificationCenter::defaultCenter();
        let panel: &AnyObject = &self.panel;
        let weak = Rc::downgrade(self);
        let resigned = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Some(n) = weak.upgrade() {
                // Clicking another app while the panel has focus dismisses it.
                if n.is_open.get() && n.sticky.get() && !n.menu_open.get() {
                    n.close();
                }
            }
        });
        let weak = Rc::downgrade(self);
        let became = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Some(n) = weak.upgrade() {
                n.sticky.set(true);
            }
        });
        let mut observers = self.observers.borrow_mut();
        unsafe {
            observers.push(center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidResignKeyNotification),
                Some(panel),
                None,
                &resigned,
            ));
            observers.push(center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidBecomeKeyNotification),
                Some(panel),
                None,
                &became,
            ));
        }
    }

    fn set_window(&self, frame: NSRect) {
        self.panel.setFrame_display(frame, true);
        // The stage keeps its top centre on the top centre of the window.
        self.stage.setFrameOrigin(NSPoint::new(
            (frame.size.width - self.geom.stage_w()) / 2.0,
            0.0,
        ));
    }

    fn target_frame(&self) -> NSRect {
        if self.is_open.get() {
            self.geom.open_frame()
        } else {
            self.geom.closed_frame(self.slots.get())
        }
    }

    fn target_shape(&self) -> CFRetained<CGMutablePath> {
        let g = self.geom;
        let mid = g.stage_w() / 2.0;
        if self.is_open.get() {
            shape_path(
                g.open_h(),
                mid - OPEN_W / 2.0,
                mid + OPEN_W / 2.0,
                g.open_h(),
                RADIUS_OPEN,
            )
        } else {
            let (left, right) = self.slots.get();
            shape_path(
                g.open_h(),
                mid - g.notch_w / 2.0 - left,
                mid + g.notch_w / 2.0 + right,
                g.notch_h,
                RADIUS_CLOSED,
            )
        }
    }

    /// Animates the shape to the current state. The window covers both shapes while it runs.
    fn morph(self: &Rc<Self>, duration: f64, curve: [f32; 4]) {
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        let to = self.target_shape();
        let (current, target) = (self.panel.frame(), self.target_frame());
        self.set_window(self.geom.frame(
            current.size.width.max(target.size.width),
            current.size.height.max(target.size.height),
        ));

        let shown = unsafe { self.mask.presentationLayer() }
            .map(|layer| unsafe { Retained::cast_unchecked::<CAShapeLayer>(layer) })
            .and_then(|layer| layer.path())
            .or_else(|| self.mask.path());
        let animation = CABasicAnimation::animationWithKeyPath(Some(&ns("path")));
        unsafe {
            animation.setFromValue(shown.as_deref().map(path_object));
            animation.setToValue(Some(path_object(&to)));
        }
        animation.setDuration(duration);
        animation.setTimingFunction(Some(&CAMediaTimingFunction::functionWithControlPoints(
            curve[0], curve[1], curve[2], curve[3],
        )));
        self.set_shape(&to);
        self.mask.addAnimation_forKey(&animation, Some(&ns("path")));

        let weak = Rc::downgrade(self);
        let _ = after(duration + 0.03, move || {
            if let Some(n) = weak.upgrade()
                && n.generation.get() == generation
            {
                n.settle();
            }
        });
    }

    fn set_shape(&self, path: &CGPath) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.mask.setPath(Some(path));
        CATransaction::commit();
    }

    // Runs once a morph has finished and nothing newer replaced it.
    fn settle(&self) {
        self.set_window(self.target_frame());
        if !self.is_open.get() {
            self.open.setHidden(true);
            app().cache.drop_thumbs();
            if let Some(pages) = self.pages.get() {
                pages.clip.unload();
            }
            if self.panel.isKeyWindow() {
                // A borderless panel only gives up key status by leaving the screen.
                self.panel.orderOut(None);
                self.panel.orderFrontRegardless();
            }
        }
    }

    fn fade(view: &NSView, alpha: f64, duration: f64) {
        let view = view.retain();
        let changes = RcBlock::new(move |ctx: NonNull<NSAnimationContext>| {
            unsafe { ctx.as_ref() }.setDuration(duration);
            view.animator().setAlphaValue(alpha);
        });
        NSAnimationContext::runAnimationGroup(&changes);
    }

    /// Opens the panel. A sticky open takes keyboard focus and stays until dismissed.
    pub fn open(self: &Rc<Self>, sticky: bool) {
        self.cancel_pending();
        if sticky {
            self.sticky.set(true);
        }
        if !self.is_open.get() {
            self.is_open.set(true);
            self.open.setHidden(false);
            self.open.setNeedsDisplay(true);
            Self::fade(&self.open, 1.0, 0.22);
            Self::fade(&self.closed, 0.0, 0.1);
            self.morph(0.34, EASE_OUT);
            self.sync_page();
        }
        if sticky {
            self.take_focus();
        }
    }

    pub fn close(self: &Rc<Self>) {
        self.cancel_pending();
        if !self.is_open.get() {
            return;
        }
        self.is_open.set(false);
        self.sticky.set(false);
        Self::fade(&self.open, 0.0, 0.12);
        Self::fade(&self.closed, 1.0, 0.2);
        self.morph(0.26, EASE_IN_OUT);
        self.after_close();
    }

    fn after_close(self: &Rc<Self>) {
        self.search.setStringValue(&ns(""));
        if let Some(pages) = self.pages.get() {
            pages.clip.reset();
        }
        self.sync_page();
    }

    /// Closes the panel and sends the paste keystroke to the app the user was working in.
    pub fn dismiss_for_paste(self: &Rc<Self>) {
        if self.panel.isKeyWindow() {
            // The panel holds keyboard focus, so it leaves at once for the keystroke to reach the app.
            self.cancel_pending();
            self.is_open.set(false);
            self.sticky.set(false);
            self.generation.set(self.generation.get().wrapping_add(1));
            self.mask.removeAllAnimations();
            self.set_shape(&self.target_shape());
            self.open.setAlphaValue(0.0);
            self.closed.setAlphaValue(1.0);
            self.settle();
            self.after_close();
        } else {
            self.close();
        }
        clipboard::paste_soon();
    }

    /// The live activity changed, so the closed notch grows or shrinks to fit it.
    pub fn activity_changed(self: &Rc<Self>) {
        let slots = match app().activities.current() {
            Some(a) if a.label.is_empty() => (ICON_SLOT, 0.0),
            Some(a) => (ICON_SLOT, LABEL.width(&a.label) + 18.0),
            None => (0.0, 0.0),
        };
        self.closed.setNeedsDisplay(true);
        if slots != self.slots.replace(slots) && !self.is_open.get() {
            self.morph(0.3, EASE_OUT);
        }
    }

    fn draw_activity(&self) {
        let Some(activity) = app().activities.current() else {
            return;
        };
        let (left, right) = self.slots.get();
        let (mid, h) = (self.geom.stage_w() / 2.0, self.geom.notch_h);
        let notch_left = mid - self.geom.notch_w / 2.0;
        draw_symbol(
            activity.icon,
            12.5,
            activity.tint,
            rect(notch_left - left + 3.0, 0.0, left - 3.0, h),
        );
        LABEL.draw(
            &activity.label,
            rect(
                mid + self.geom.notch_w / 2.0 + 6.0,
                (h - 15.0) / 2.0,
                right - 8.0,
                15.0,
            ),
        );
    }

    fn take_focus(&self) {
        self.panel.makeKeyAndOrderFront(None);
        if self.page.get() == Page::Clipboard {
            self.panel.makeFirstResponder(Some(&self.search));
        } else {
            self.panel.makeFirstResponder(Some(&self.open));
        }
    }

    fn cancel_pending(&self) {
        if let Some(timer) = self.pending.borrow_mut().take() {
            timer.invalidate();
        }
    }

    /// Applies the hover rule to where the pointer is now. A menu swallows the exit event.
    pub fn recheck_hover(self: &Rc<Self>) {
        self.hover(contains(self.panel.frame(), NSEvent::mouseLocation()));
    }

    /// Shows a menu and waits for it. The panel stays open under the menu, and afterwards
    /// it follows the pointer again if the menu took its keyboard focus.
    pub fn track_menu(self: &Rc<Self>, show: impl FnOnce()) {
        self.menu_open.set(true);
        show();
        self.menu_open.set(false);
        if self.sticky.get() && !self.panel.isKeyWindow() {
            self.sticky.set(false);
        }
        self.recheck_hover();
    }

    fn hover(self: &Rc<Self>, inside: bool) {
        self.cancel_pending();
        let weak = Rc::downgrade(self);
        if inside && !self.is_open.get() && settings::get(Flag::HoverOpen) {
            // A short dwell keeps a pointer that only crosses the notch from opening it.
            *self.pending.borrow_mut() = Some(after(0.15, move || {
                if let Some(n) = weak.upgrade() {
                    n.open(false);
                }
            }));
        } else if !inside && self.is_open.get() && !self.sticky.get() {
            *self.pending.borrow_mut() = Some(after(0.35, move || {
                if let Some(n) = weak.upgrade()
                    && !contains(n.panel.frame(), NSEvent::mouseLocation())
                {
                    n.close();
                }
            }));
        }
    }

    pub fn set_page(self: &Rc<Self>, page: Page) {
        self.page.set(page);
        self.open.setNeedsDisplay(true);
        self.sync_page();
        if self.panel.isKeyWindow() {
            self.take_focus();
        }
    }

    /// Shows the view of the current page and loads what it displays.
    fn sync_page(self: &Rc<Self>) {
        let Some(pages) = self.pages.get() else {
            return;
        };
        let (page, visible) = (self.page.get(), self.is_open.get());
        self.search.setHidden(page != Page::Clipboard);
        pages.clip.view.setHidden(page != Page::Clipboard);
        pages.agents.view.setHidden(page != Page::Agents);
        pages.media.view.setHidden(page != Page::Media);
        app().media.set_visible(visible && page == Page::Media);
        app()
            .agents
            .set_page_visible(visible && page == Page::Agents);
        if !visible {
            return;
        }
        match page {
            Page::Clipboard => pages.clip.reload(),
            Page::Agents => pages.agents.reload(),
            Page::Media => {
                app().media.refresh();
                pages.media.view.setNeedsDisplay(true);
            }
        }
    }

    fn search_changed(self: &Rc<Self>) {
        if let Some(pages) = self.pages.get() {
            pages.clip.reload();
        }
    }

    /// A copy was stored while this notch exists.
    pub fn clipboard_changed(self: &Rc<Self>) {
        if self.is_open.get() && self.page.get() == Page::Clipboard {
            self.open.setNeedsDisplay(true);
            self.sync_page();
        }
    }

    pub fn activate_clip(&self) {
        if let Some(pages) = self.pages.get() {
            pages.clip.activate_selected();
        }
    }

    pub fn agents_changed(&self) {
        if let Some(pages) = self.pages.get()
            && self.is_open.get()
            && self.page.get() == Page::Agents
        {
            pages.agents.reload();
        }
    }

    pub fn media_changed(&self) {
        if let Some(pages) = self.pages.get()
            && self.is_open.get()
            && self.page.get() == Page::Media
        {
            pages.media.view.setNeedsDisplay(true);
        }
    }

    /// A setting changed, so anything that shows one is drawn again.
    pub fn settings_changed(self: &Rc<Self>) {
        self.open.setNeedsDisplay(true);
        self.closed.setNeedsDisplay(true);
        self.sync_page();
    }

    /// Writes a picture of the open panel to a PNG file without showing it on screen.
    pub fn snapshot(self: &Rc<Self>, path: &str) {
        let was_open = self.is_open.replace(true);
        self.sync_page();
        let bounds = self.open.bounds();
        let (hidden, alpha) = (self.open.isHidden(), self.open.alphaValue());
        self.open.setHidden(false);
        self.open.setAlphaValue(1.0);
        let cache = self.open.bitmapImageRepForCachingDisplayInRect(bounds);
        if let Some(cache) = &cache {
            self.open.cacheDisplayInRect_toBitmapImageRep(bounds, cache);
        }
        self.open.setHidden(hidden);
        self.open.setAlphaValue(alpha);
        self.is_open.set(was_open);
        self.sync_page();
        let Some(cache) = cache else { return };
        let (w, h) = (cache.pixelsWide(), cache.pixelsHigh());
        // The black background belongs to a layer, so it is painted here under the cached drawing.
        let rep = images::render(w, h, || {
            let whole = rect(0.0, 0.0, w as f64, h as f64);
            Rgba::BLACK.ns().setFill();
            NSBezierPath::fillRect(whole);
            unsafe {
                cache.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                    whole,
                    NSRect::ZERO,
                    NSCompositingOperation::SourceOver,
                    1.0,
                    false,
                    None,
                );
            }
        });
        if let Some(png) = rep.and_then(|rep| images::png_data(&rep)) {
            png.writeToFile_atomically(&ns(path), true);
        }
    }

    fn search_command(self: &Rc<Self>, selector: Sel) -> bool {
        let Some(pages) = self.pages.get() else {
            return false;
        };
        let empty = self.search.stringValue().is_empty();
        if selector == sel!(cancelOperation:) {
            if empty {
                self.close();
            } else {
                self.search.setStringValue(&ns(""));
                self.search_changed();
            }
            return true;
        }
        // Left and right move the text cursor once there is text to move through.
        let forward = selector == sel!(moveDown:)
            || selector == sel!(insertTab:)
            || (empty && selector == sel!(moveRight:));
        let backward = selector == sel!(moveUp:)
            || selector == sel!(insertBacktab:)
            || (empty && selector == sel!(moveLeft:));
        if forward || backward {
            pages.clip.move_selection(forward);
            return true;
        }
        if selector == sel!(insertNewline:) {
            pages.clip.activate_selected();
            return true;
        }
        false
    }

    fn bar(&self) -> Bar {
        let cy = self.geom.strip_h() / 2.0;
        let tab = |i: usize| rect(12.0 + i as f64 * 34.0, cy - 12.0, 30.0, 24.0);
        // The camera housing hides the middle of the bar, so nothing is placed there.
        let (left_end, right_start) = if self.geom.has_notch {
            (
                OPEN_W / 2.0 - self.geom.notch_w / 2.0 - 10.0,
                OPEN_W / 2.0 + self.geom.notch_w / 2.0 + 10.0,
            )
        } else {
            (OPEN_W / 2.0 + 90.0, OPEN_W / 2.0 + 100.0)
        };
        let search_x = 12.0 + 3.0 * 34.0 + 4.0;
        let more = rect(OPEN_W - 12.0 - 26.0, cy - 12.0, 26.0, 24.0);
        let pause = rect(more.origin.x - 30.0, cy - 12.0, 26.0, 24.0);
        Bar {
            tabs: [tab(0), tab(1), tab(2)],
            search: rect(search_x, cy - 12.0, left_end - search_x, 24.0),
            count: rect(
                right_start,
                cy - 8.0,
                pause.origin.x - 8.0 - right_start,
                16.0,
            ),
            pause,
            more,
        }
    }

    fn search_field_frame(&self) -> NSRect {
        let s = self.bar().search;
        rect(
            s.origin.x + 22.0,
            s.origin.y + 4.0,
            s.size.width - 28.0,
            17.0,
        )
    }

    fn draw_bar(&self) {
        let bar = self.bar();
        for (i, (page, icon)) in PAGES.iter().enumerate() {
            let selected = *page == self.page.get();
            if selected {
                fill_rrect(bar.tabs[i], 7.0, Rgba::white(0.16));
            }
            draw_symbol(
                icon,
                12.5,
                Rgba::white(if selected { 1.0 } else { 0.5 }),
                bar.tabs[i],
            );
        }
        if self.page.get() == Page::Clipboard {
            fill_rrect(bar.search, 7.0, Rgba::white(0.09));
            let s = bar.search;
            draw_symbol(
                "magnifyingglass",
                11.0,
                Rgba::white(0.5),
                rect(s.origin.x + 4.0, s.origin.y, 18.0, s.size.height),
            );
            let total = app().store.counts().all;
            let label = if total == 1 {
                "1 clip".to_string()
            } else {
                format!("{total} clips")
            };
            Text::new(11.0, Rgba::white(0.42))
                .right()
                .draw(&label, bar.count);
        }
        let (icon, color) = if settings::get(Flag::Paused) {
            ("play.fill", crate::activity::ORANGE)
        } else {
            ("pause.fill", Rgba::white(0.5))
        };
        draw_symbol(icon, 11.0, color, bar.pause);
        draw_symbol("ellipsis", 12.0, Rgba::white(0.5), bar.more);
    }

    fn bar_click(self: &Rc<Self>, p: NSPoint) {
        let bar = self.bar();
        for (i, (page, _)) in PAGES.iter().enumerate() {
            if contains(bar.tabs[i], p) {
                self.set_page(*page);
                return;
            }
        }
        if contains(bar.pause, p) {
            settings::set(Flag::Paused, !settings::get(Flag::Paused));
            app().settings_changed();
        } else if contains(bar.more, p) {
            let menu = status::build_menu(self.mtm);
            let below = NSPoint::new(
                bar.more.origin.x,
                bar.more.origin.y + bar.more.size.height + 4.0,
            );
            self.track_menu(|| menu.popup_at(below, &self.open));
            *self.menu.borrow_mut() = Some(menu);
        }
    }
}
