//! One notch window per screen: the black shape, its open and closed states, the cards that drop
//! out of the closed one, and the top bar.

use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, Message, msg_send, sel};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSAppearance, NSAppearanceCustomization,
    NSAppearanceNameDarkAqua, NSBezierPath, NSColor, NSDraggingInfo, NSEvent, NSScreen,
    NSTextField, NSView, NSWindowAnimationBehavior, NSWindowCollectionBehavior,
    NSWindowDidResignKeyNotification, NSWorkspace,
};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGMutablePath, CGPath};
use objc2_foundation::{
    NSAffineTransform, NSNotification, NSNotificationCenter, NSPoint, NSRect, NSTimer,
};
use objc2_quartz_core::{
    CABasicAnimation, CAMediaTiming, CAMediaTimingFunction, CAShapeLayer, CATransaction,
};

use crate::activity::{Activity, LABEL};
use crate::agents::AgentsPage;
use crate::app::{app, is_sample};
use crate::card::{Act, CARD_H};
use crate::clip_page::ClipPage;
use crate::clipboard;
use crate::desk;
use crate::draw::{Rgba, Text, Weight, contains, draw_symbol, fill_rrect, rect};
use crate::focus::FocusPage;
use crate::images;
use crate::media::MediaPage;
use crate::menu::Menu;
use crate::objc::{Canvas, DragInfo, Handler, Panel, Target, after, ns, text_field};
use crate::settings::{self, Flag, Number};
use crate::shelf::{self, ShelfPage};
use crate::status;
use crate::system::SystemPage;

/// Width of the concave corner on each side of the shape, where it meets the screen edge.
pub const EAR: f64 = 8.0;
pub const OPEN_W: f64 = 700.0;
/// Height of the page area under the top bar.
pub const BODY_H: f64 = 162.0;
const RADIUS_CLOSED: f64 = 8.0;
const RADIUS_CARD: f64 = 18.0;
const RADIUS_OPEN: f64 = 22.0;
/// Sits above the menu bar (24) and status items (25).
const WINDOW_LEVEL: isize = 27;
/// Width a live activity adds left of the closed notch for its icon.
const ICON_SLOT: f64 = 32.0;
/// Length of the bar of a gauge, and the width a gauge adds right of the closed notch. The width
/// has room for "100%", so that the notch keeps its size while the number changes.
const BAR_W: f64 = 52.0;
const GAUGE_SLOT: f64 = BAR_W + 58.0;
const EASE_OUT: [f32; 4] = [0.2, 0.9, 0.25, 1.0];
const EASE_IN_OUT: [f32; 4] = [0.4, 0.0, 0.2, 1.0];
const KEY_ESCAPE: u16 = 53;
/// How far the window reaches over the top edge of the screen.
const OVERLAP: f64 = 1.0;
/// A pointer that moved farther than this since the dwell began has not come to rest.
const DWELL_SLOP: f64 = 4.0;
/// How long the pointer rests on a button of the bar before its name appears.
const TIP_DWELL: f64 = 0.5;
const TIP: Text = Text::new(11.0, Rgba::white(0.92))
    .weight(Weight::Medium)
    .center();

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Clipboard,
    Shelf,
    Agents,
    Media,
    Focus,
    System,
}

impl Page {
    /// In the order of the tabs.
    pub const ALL: [Page; 6] = [
        Page::Clipboard,
        Page::Shelf,
        Page::Agents,
        Page::Media,
        Page::Focus,
        Page::System,
    ];

    /// Name for "lite-notch ctl".
    pub fn key(self) -> &'static str {
        match self {
            Page::Clipboard => "clipboard",
            Page::Shelf => "shelf",
            Page::Agents => "agents",
            Page::Media => "media",
            Page::Focus => "focus",
            Page::System => "system",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Page::Clipboard => "Clipboard",
            Page::Shelf => "Shelf",
            Page::Agents => "AI Sessions",
            Page::Media => "Now Playing",
            Page::Focus => "Focus and Tasks",
            Page::System => "System",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Page::Clipboard => "doc.on.clipboard",
            Page::Shelf => "tray",
            Page::Agents => "sparkles",
            Page::Media => "music.note",
            Page::Focus => "timer",
            Page::System => "gauge.with.dots.needle.33percent",
        }
    }
}

/// A button of the top bar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Tab(Page),
    Pause,
    Pin,
    More,
}

/// What a live activity adds to the closed notch.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Room {
    left: f64,
    right: f64,
    /// Height of a card, which hangs under the notch.
    below: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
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
            // The two areas and the frame disagree for a moment while the resolution changes.
            let notch_w = notch_w.clamp(100.0, 400.0);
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

    // A window that shows this size at the top centre of the screen. It reaches over the edge,
    // because a pointer pushed against the edge would otherwise count as outside.
    fn frame(&self, width: f64, height: f64) -> NSRect {
        let cx = self.screen.origin.x + self.screen.size.width / 2.0;
        let top = self.screen.origin.y + self.screen.size.height;
        rect(cx - width / 2.0, top - height, width, height + OVERLAP)
    }

    fn open_frame(&self) -> NSRect {
        self.frame(self.stage_w(), self.open_h())
    }

    fn closed_frame(&self, room: Room) -> NSRect {
        self.frame(
            self.notch_w + 2.0 * room.left.max(room.right) + 2.0 * EAR,
            self.notch_h + room.below,
        )
    }

    /// The visible part of closed_frame, which is wider on one side when only that side has a label.
    fn closed_shape(&self, room: Room) -> NSRect {
        let frame = self.closed_frame(room);
        let spare = room.left.max(room.right);
        rect(
            frame.origin.x + spare - room.left,
            frame.origin.y,
            frame.size.width - 2.0 * spare + room.left + room.right,
            frame.size.height,
        )
    }
}

fn is_pointer_over(frame: NSRect) -> bool {
    contains(frame, desk::pointer())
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

struct Pages {
    clip: Rc<ClipPage>,
    shelf: Rc<ShelfPage>,
    agents: Rc<AgentsPage>,
    media: MediaPage,
    focus: Rc<FocusPage>,
    system: SystemPage,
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
    /// The name of the button under the pointer, over the page.
    tip: Retained<Canvas>,
    tip_timer: RefCell<Option<Retained<NSTimer>>>,
    pointed: Cell<Option<Button>>,
    pub search: Retained<NSTextField>,
    search_delegate: OnceCell<Retained<Target>>,
    pages: OnceCell<Pages>,
    observers: RefCell<Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>>,
    is_open: Cell<bool>,
    /// Stays open until it is closed by hand, whatever the pointer and the keyboard do.
    pinned: Cell<bool>,
    page: Cell<Page>,
    generation: Cell<u32>,
    pending: RefCell<Option<Retained<NSTimer>>>,
    /// Where the pointer was when the wait before opening began.
    dwell: Cell<Option<NSPoint>>,
    room: Cell<Room>,
    /// The menu that was shown last. What someone chose in it is only carried out afterwards.
    menu: RefCell<Option<Menu>>,
    menu_open: Cell<bool>,
    /// The drag over the window that was looked at last, and whether the shelf can keep it.
    drag: Cell<Option<(isize, bool)>>,
    /// Something the shelf can keep is held over the window, which keeps the panel open.
    drag_held: Cell<bool>,
    /// Asks where the pointer is, from the end of a drag here until a hover event arrives.
    pointer_check: RefCell<Option<Retained<NSTimer>>>,
    /// A full-screen app has this display, so the window shows only while the panel is open.
    aside: Cell<bool>,
}

struct RootHandler(Weak<Notch>);
struct ClosedHandler(Weak<Notch>);
struct OpenHandler(Weak<Notch>);
struct TipHandler(Weak<Notch>);

impl Handler for RootHandler {
    fn mouse_entered(&self, _view: &Canvas) {
        if let Some(n) = self.0.upgrade() {
            n.stop_pointer_check();
            if n.is_open.get() {
                app().presence.someone_is_here();
            }
            n.hover(true);
        }
    }

    fn mouse_exited(&self, _view: &Canvas) {
        if let Some(n) = self.0.upgrade() {
            n.point_at(None);
            n.hover(false);
        }
    }

    fn mouse_moved(&self, view: &Canvas, p: NSPoint) {
        if let Some(n) = self.0.upgrade() {
            n.point_at(n.button_at(n.open.convertPoint_fromView(p, Some(view))));
            n.pointer_moved();
        }
    }

    fn drag_over(&self, _view: &Canvas, info: &DragInfo) -> bool {
        self.0.upgrade().is_some_and(|n| n.drag_over(info))
    }

    fn drag_left(&self, _view: &Canvas) {
        if let Some(n) = self.0.upgrade() {
            n.release_drag();
        }
    }

    fn dropped(&self, _view: &Canvas, info: &DragInfo) -> bool {
        let taken = app().shelf.take(&info.draggingPasteboard());
        if let Some(n) = self.0.upgrade() {
            n.release_drag();
        }
        taken
    }
}

impl Handler for ClosedHandler {
    fn draw(&self, _view: &Canvas, _dirty: NSRect) {
        if let Some(n) = self.0.upgrade() {
            n.draw_activity();
        }
    }

    fn mouse_down(&self, _view: &Canvas, p: NSPoint, _ev: &NSEvent) {
        if let Some(n) = self.0.upgrade() {
            n.closed_click(p);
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

impl Handler for TipHandler {
    fn draw(&self, view: &Canvas, _dirty: NSRect) {
        if let Some(n) = self.0.upgrade()
            && let Some(button) = n.pointed.get()
        {
            let bounds = view.bounds();
            fill_rrect(bounds, 7.0, Rgba(0.2, 0.2, 0.21, 1.0));
            TIP.draw(
                n.button_name(button),
                rect(0.0, 3.5, bounds.size.width, 15.0),
            );
        }
    }
}

impl Notch {
    pub fn new(mtm: MainThreadMarker, geom: Geom) -> Rc<Notch> {
        let (stage_w, stage_h) = (geom.stage_w(), geom.open_h());

        let panel = Panel::new(mtm, geom.closed_frame(Room::default()));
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
        root.registerForDraggedTypes(&shelf::accepted_types());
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

        let search = text_field(mtm, "Search");
        open.addSubview(&search);
        let tip = Canvas::new(mtm, rect(0.0, 0.0, 10.0, 22.0));
        tip.setHidden(true);

        let notch = Rc::new(Notch {
            mtm,
            geom,
            panel,
            root,
            stage,
            mask,
            closed,
            open,
            tip,
            tip_timer: RefCell::new(None),
            pointed: Cell::new(None),
            search,
            search_delegate: OnceCell::new(),
            pages: OnceCell::new(),
            observers: RefCell::new(Vec::new()),
            is_open: Cell::new(false),
            pinned: Cell::new(false),
            page: Cell::new(Page::Clipboard),
            generation: Cell::new(0),
            pending: RefCell::new(None),
            dwell: Cell::new(None),
            room: Cell::new(Room::default()),
            menu: RefCell::new(None),
            menu_open: Cell::new(false),
            drag: Cell::new(None),
            drag_held: Cell::new(false),
            pointer_check: RefCell::new(None),
            aside: Cell::new(false),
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
        notch
            .tip
            .set_handler(Rc::new(TipHandler(Rc::downgrade(&notch))));

        let pages = Pages {
            clip: ClipPage::new(mtm, &notch),
            shelf: ShelfPage::new(mtm, &notch),
            agents: AgentsPage::new(mtm, &notch),
            media: MediaPage::new(mtm, &notch),
            focus: FocusPage::new(mtm, &notch),
            system: SystemPage::new(mtm, &notch),
        };
        notch.open.addSubview(&pages.clip.view);
        notch.open.addSubview(&pages.shelf.view);
        notch.open.addSubview(&pages.agents.view);
        notch.open.addSubview(&pages.media.view);
        notch.open.addSubview(&pages.focus.view);
        notch.open.addSubview(&pages.system.view);
        notch.open.addSubview(&notch.tip);
        let _ = notch.pages.set(pages);

        notch.search.setFrame(notch.search_field_frame());
        notch.wire_search();
        notch.observe_key_status();
        notch.mask.setPath(Some(&notch.target_shape()));
        notch.set_window(notch.target_frame());
        if !is_sample() {
            desk::show(&notch.panel);
        }
        notch
    }

    pub fn teardown(&self) {
        self.cancel_pending();
        self.hide_tip();
        let center = NSNotificationCenter::defaultCenter();
        for observer in self.observers.borrow_mut().drain(..) {
            unsafe { center.removeObserver(&*(Retained::as_ptr(&observer) as *const AnyObject)) };
        }
        desk::hide(&self.panel);
        // An open page keeps a timer running, and nothing else would stop it.
        if self.is_open.replace(false) {
            app().sync_visible_pages();
        }
    }

    pub fn is_open(&self) -> bool {
        self.is_open.get()
    }

    pub fn shows(&self, page: Page) -> bool {
        self.is_open.get() && self.page.get() == page
    }

    /// Whether the window is right for a display of this shape. macOS moves windows by itself when
    /// a display goes away.
    pub fn fits(&self, geom: Geom) -> bool {
        let (frame, home) = (self.panel.frame(), geom.frame(0.0, 0.0));
        let middle = frame.origin.x + frame.size.width / 2.0;
        let top = frame.origin.y + frame.size.height;
        self.geom == geom
            && (middle - home.origin.x).abs() < 1.0
            && (top - home.origin.y - home.size.height).abs() < 1.0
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
                if n.is_open.get() && !n.menu_open.get() && !n.pinned.get() {
                    n.close();
                }
            }
        });
        let observer = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidResignKeyNotification),
                Some(panel),
                None,
                &resigned,
            )
        };
        self.observers.borrow_mut().push(observer);
    }

    fn set_window(&self, frame: NSRect) {
        self.panel.setFrame_display(frame, true);
        // The top centre of the stage stays on the top centre of the screen.
        self.stage.setFrameOrigin(NSPoint::new(
            (frame.size.width - self.geom.stage_w()) / 2.0,
            OVERLAP,
        ));
    }

    fn target_frame(&self) -> NSRect {
        if self.is_open.get() {
            self.geom.open_frame()
        } else {
            self.geom.closed_frame(self.room.get())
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
            let room = self.room.get();
            shape_path(
                g.open_h(),
                mid - g.notch_w / 2.0 - room.left,
                mid + g.notch_w / 2.0 + room.right,
                g.notch_h + room.below,
                if room.below > 0.0 {
                    RADIUS_CARD
                } else {
                    RADIUS_CLOSED
                },
            )
        }
    }

    /// Animates the shape to the current state. The window covers both shapes while it runs.
    fn morph(self: &Rc<Self>, duration: f64, curve: [f32; 4]) {
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        let to = self.target_shape();
        if NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() {
            self.set_shape(&to);
            self.settle();
            return;
        }
        let (current, target) = (self.panel.frame(), self.target_frame());
        self.set_window(self.geom.frame(
            current.size.width.max(target.size.width),
            current.size.height.max(target.size.height) - OVERLAP,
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
                pages.shelf.unload();
            }
            if self.aside.get() {
                desk::hide(&self.panel);
            } else {
                self.give_keyboard_back();
            }
        }
    }

    fn give_keyboard_back(&self) {
        if desk::has_keyboard(&self.panel) {
            // A borderless panel only gives up key status by leaving the screen.
            desk::hide(&self.panel);
            desk::show(&self.panel);
        }
    }

    /// Leaves the display to a full-screen app, or comes back. The keyboard shortcut still opens
    /// the panel there.
    pub fn set_aside(&self, aside: bool) {
        if aside == self.aside.replace(aside) || self.is_open.get() {
            return;
        }
        if aside {
            desk::hide(&self.panel);
        } else {
            desk::show(&self.panel);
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

    /// Opens the panel. With the keyboard it stays until it is dismissed, and otherwise it follows
    /// the pointer.
    pub fn open(self: &Rc<Self>, with_keyboard: bool) {
        self.cancel_pending();
        app().presence.someone_is_here();
        if !self.is_open.get() {
            self.is_open.set(true);
            if self.aside.get() {
                desk::show(&self.panel);
            }
            self.open.setHidden(false);
            self.open.setNeedsDisplay(true);
            Self::fade(&self.open, 1.0, 0.22);
            Self::fade(&self.closed, 0.0, 0.1);
            self.morph(0.34, EASE_OUT);
            self.sync_page();
        }
        if with_keyboard {
            self.take_focus();
        }
    }

    pub fn close(self: &Rc<Self>) {
        self.cancel_pending();
        self.stop_pointer_check();
        self.point_at(None);
        self.pinned.set(false);
        let covered = app().is_notch_covered();
        if !self.is_open.replace(false) {
            return;
        }
        if desk::has_keyboard(&self.panel) {
            // What is typed from now on is meant for the app behind the panel, so the panel gives
            // the keyboard back at once and skips the animation.
            self.generation.set(self.generation.get().wrapping_add(1));
            self.mask.removeAllAnimations();
            self.set_shape(&self.target_shape());
            self.open.setAlphaValue(0.0);
            self.closed.setAlphaValue(1.0);
            self.settle();
        } else {
            Self::fade(&self.open, 0.0, 0.12);
            Self::fade(&self.closed, 1.0, 0.2);
            self.morph(0.26, EASE_IN_OUT);
        }
        self.search.setStringValue(&ns(""));
        if let Some(pages) = self.pages.get() {
            pages.clip.reset();
        }
        self.sync_page();
        if covered {
            app().activities.can_be_seen();
        }
    }

    /// Closes the panel after someone chose something in it. A pinned one stays, and only gives
    /// the keyboard back.
    pub fn finish(self: &Rc<Self>) {
        if self.pinned.get() {
            self.give_keyboard_back();
        } else {
            self.close();
        }
    }

    /// Whether the panel is pinned while another app has the keyboard.
    pub fn stands_by(&self) -> bool {
        self.pinned.get() && !desk::has_keyboard(&self.panel)
    }

    /// Gives the keyboard back if the panel has it, for the Command-V that follows a copy. Returns
    /// whether it did.
    pub fn return_keyboard(self: &Rc<Self>) -> bool {
        let has_keyboard = desk::has_keyboard(&self.panel);
        if has_keyboard {
            self.finish();
        }
        has_keyboard
    }

    /// Sends the paste keystroke to the app the user was working in.
    pub fn dismiss_for_paste(self: &Rc<Self>) {
        self.finish();
        clipboard::paste_soon();
    }

    /// The live activity changed, so the closed notch grows or shrinks to fit it. Without cards it
    /// shows the label beside the notch.
    pub fn activity_changed(self: &Rc<Self>, cards: bool) {
        let room = app()
            .activities
            .current()
            .map_or(Room::default(), |a| self.room_for(&a, cards));
        // The view is as tall as what it shows, because its size costs memory.
        let height = self.geom.notch_h + room.below;
        self.closed.setFrame(rect(
            0.0,
            self.geom.open_h() - height,
            self.geom.stage_w(),
            height,
        ));
        self.closed.setNeedsDisplay(true);
        if room != self.room.replace(room) && !self.is_open.get() {
            if room.below > 0.0 {
                // A pointer that was about to open the panel gets to see the card first.
                self.cancel_pending();
            }
            self.morph(0.3, EASE_OUT);
        }
    }

    fn room_for(&self, activity: &Activity, cards: bool) -> Room {
        if let Some(card) = activity.shown_card().filter(|_| cards) {
            let side = ((card.width() - self.geom.notch_w) / 2.0).max(0.0);
            return Room {
                left: side,
                right: side,
                below: CARD_H,
            };
        }
        let right = if activity.level.is_some() {
            GAUGE_SLOT
        } else if activity.label.is_empty() {
            0.0
        } else {
            LABEL.width(&activity.label) + 18.0
        };
        Room {
            left: ICON_SLOT,
            right,
            below: 0.0,
        }
    }

    /// Frame of the card in the view of the closed notch.
    fn card_frame(&self) -> NSRect {
        let room = self.room.get();
        let width = room.left + self.geom.notch_w + room.right;
        rect(
            (self.geom.stage_w() - width) / 2.0,
            self.geom.notch_h,
            width,
            room.below,
        )
    }

    /// Whether the pointer is on a card that hangs from the notch.
    pub fn is_card_pointed_at(&self) -> bool {
        let room = self.room.get();
        !self.is_open.get() && room.below > 0.0 && is_pointer_over(self.geom.closed_shape(room))
    }

    /// Presses the button of a card, or opens the page that tells more about what the notch shows.
    fn closed_click(self: &Rc<Self>, p: NSPoint) {
        let activities = &app().activities;
        let (page, act) = (activities.page(true), self.card_button_at(p));
        activities.dismiss_card();
        if let Some(act) = act {
            act.run();
            return;
        }
        if let Some(page) = page {
            self.set_page(page);
        }
        self.open(false);
    }

    fn card_button_at(&self, p: NSPoint) -> Option<Act> {
        if self.room.get().below == 0.0 {
            return None;
        }
        let activity = app().activities.current()?;
        let card = activity.shown_card()?;
        let button = card.button_rect(self.card_frame())?;
        contains(button, p).then_some(card.button?.1)
    }

    fn draw_activity(&self) {
        let Some(activity) = app().activities.current() else {
            return;
        };
        let Room { left, right, below } = self.room.get();
        if let Some(card) = activity.shown_card().filter(|_| below > 0.0) {
            card.draw(activity.icon, activity.tint, self.card_frame());
            return;
        }
        let (mid, h) = (self.geom.stage_w() / 2.0, self.geom.notch_h);
        let notch_left = mid - self.geom.notch_w / 2.0;
        draw_symbol(
            activity.icon,
            12.5,
            activity.tint,
            rect(notch_left - left + 3.0, 0.0, left - 3.0, h),
        );
        let notch_right = mid + self.geom.notch_w / 2.0;
        let label = |from: f64| {
            rect(
                notch_right + from,
                (h - 15.0) / 2.0,
                right - from - 2.0,
                15.0,
            )
        };
        let Some(level) = activity.level else {
            LABEL.draw(&activity.label, label(6.0));
            return;
        };
        let bar = |w: f64| rect(notch_right + 8.0, h / 2.0 - 2.0, w, 4.0);
        fill_rrect(bar(BAR_W), 2.0, Rgba::white(0.22));
        if level > 0.0 {
            fill_rrect(bar((BAR_W * level).max(4.0)), 2.0, LABEL.color);
        }
        LABEL.draw(&activity.label, label(BAR_W + 16.0));
    }

    fn take_focus(&self) {
        desk::take_keyboard(&self.panel);
        match (self.page.get(), self.pages.get()) {
            (Page::Clipboard, _) => self.panel.makeFirstResponder(Some(&self.search)),
            (Page::Focus, Some(pages)) => self.panel.makeFirstResponder(Some(&pages.focus.field)),
            _ => self.panel.makeFirstResponder(Some(&self.open)),
        };
    }

    fn cancel_pending(&self) {
        self.dwell.set(None);
        if let Some(timer) = self.pending.borrow_mut().take() {
            timer.invalidate();
        }
    }

    /// Applies the hover rule to where the pointer is now. A menu swallows the exit event.
    pub fn recheck_hover(self: &Rc<Self>) {
        self.hover(is_pointer_over(self.panel.frame()));
    }

    /// Shows a menu and waits for it. The panel stays open under the menu, and afterwards
    /// it follows the pointer again if the menu took its keyboard focus.
    pub fn show_menu(self: &Rc<Self>, menu: Menu, show: impl FnOnce(&Menu)) {
        self.menu_open.set(true);
        show(&menu);
        self.menu_open.set(false);
        *self.menu.borrow_mut() = Some(menu);
        self.recheck_hover();
    }

    fn hover(self: &Rc<Self>, inside: bool) {
        self.cancel_pending();
        if self.drag_held.get() || self.menu_open.get() {
            return;
        }
        if inside {
            self.pointer_moved();
        } else if self.is_open.get() && !desk::has_keyboard(&self.panel) && !self.pinned.get() {
            let weak = Rc::downgrade(self);
            *self.pending.borrow_mut() = Some(after(0.35, move || {
                if let Some(n) = weak.upgrade()
                    && !is_pointer_over(n.panel.frame())
                {
                    n.close();
                }
            }));
        }
    }

    /// Opens the closed notch once the pointer rests on it. A pointer on its way to a browser tab
    /// keeps moving and passes.
    fn pointer_moved(self: &Rc<Self>) {
        if self.is_open.get() || self.drag_held.get() || !settings::get(Flag::HoverOpen) {
            return;
        }
        // On a card the pointer is on its way to the button.
        let room = self.room.get();
        if room.below > 0.0 || !is_pointer_over(self.geom.closed_shape(room)) {
            self.cancel_pending();
            return;
        }
        let p = desk::pointer();
        let rests = |q: NSPoint| (p.x - q.x).hypot(p.y - q.y) <= DWELL_SLOP;
        if self.dwell.get().is_some_and(rests) {
            return;
        }
        self.cancel_pending();
        self.dwell.set(Some(p));
        let weak = Rc::downgrade(self);
        let delay = settings::number(Number::HoverDelay) as f64 / 1000.0;
        *self.pending.borrow_mut() = Some(after(delay, move || {
            if let Some(n) = weak.upgrade() {
                if let Some(page) = app().activities.page(false) {
                    n.set_page(page);
                }
                n.open(false);
            }
        }));
    }

    /// A drag is over the window. One that the shelf can keep opens the panel there.
    fn drag_over(self: &Rc<Self>, info: &DragInfo) -> bool {
        // What is dragged out of the panel is not taken back in.
        if info.draggingSource().is_some() {
            return false;
        }
        let number = info.draggingSequenceNumber();
        let takes = match self.drag.get() {
            Some((known, takes)) if known == number => takes,
            _ => shelf::can_take(&info.draggingPasteboard()),
        };
        self.drag.set(Some((number, takes)));
        if takes && !self.drag_held.replace(true) {
            self.set_page(Page::Shelf);
            self.open(false);
        }
        takes
    }

    /// The drag was dropped, cancelled, or moved away.
    fn release_drag(self: &Rc<Self>) {
        if self.drag_held.replace(false) {
            self.page_changed(Page::Shelf);
            self.recheck_hover();
            self.start_pointer_check();
        }
    }

    // AppKit reports a pointer that leaves only if it reported it entering, and during a drag it
    // does not. A pointer that lies still after the drop and then leaves would go unnoticed.
    fn start_pointer_check(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let next = after(1.0, move || {
            if let Some(n) = weak.upgrade()
                && n.is_open.get()
            {
                n.recheck_hover();
                n.start_pointer_check();
            }
        });
        // Two checks at once would each put off the closing that the other one began.
        if let Some(old) = self.pointer_check.borrow_mut().replace(next) {
            old.invalidate();
        }
    }

    fn stop_pointer_check(&self) {
        if let Some(timer) = self.pointer_check.borrow_mut().take() {
            timer.invalidate();
        }
    }

    pub fn is_drag_held(&self) -> bool {
        self.drag_held.get()
    }

    /// Closes the panel once the pointer has left it. A drag delivers no hover events.
    pub fn close_if_pointer_left(self: &Rc<Self>) {
        if !self.pinned.get() && !is_pointer_over(self.panel.frame()) {
            self.close();
        }
    }

    pub fn set_page(self: &Rc<Self>, page: Page) {
        self.page.set(page);
        self.open.setNeedsDisplay(true);
        self.sync_page();
        if desk::has_keyboard(&self.panel) {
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
        pages.shelf.view.setHidden(page != Page::Shelf);
        pages.agents.view.setHidden(page != Page::Agents);
        pages.media.view.setHidden(page != Page::Media);
        pages.focus.view.setHidden(page != Page::Focus);
        pages.system.view.setHidden(page != Page::System);
        app().sync_visible_pages();
        if !visible {
            return;
        }
        match page {
            Page::Clipboard => {
                self.count_clips();
                pages.clip.reload();
            }
            Page::Shelf => pages.shelf.reload(),
            Page::Agents => pages.agents.reload(),
            Page::Media => {
                if !is_sample() {
                    app().media.refresh();
                }
                pages.media.view.setNeedsDisplay(true);
            }
            Page::Focus => pages.focus.reload(),
            Page::System => pages.system.view.setNeedsDisplay(true),
        }
    }

    fn count_clips(&self) {
        let hint = match app().store.counts().all {
            1 => "Search 1 clip".to_string(),
            n => format!("Search {n} clips"),
        };
        self.search.setPlaceholderString(Some(&ns(&hint)));
    }

    fn search_changed(self: &Rc<Self>) {
        if let Some(pages) = self.pages.get() {
            pages.clip.reload();
        }
    }

    /// A copy was stored while this notch exists.
    pub fn clipboard_changed(&self) {
        if let Some(pages) = self.pages.get()
            && self.shows(Page::Clipboard)
        {
            self.open.setNeedsDisplay(true);
            self.count_clips();
            pages.clip.refresh();
        }
    }

    pub fn forget_copied(&self) {
        if let Some(pages) = self.pages.get() {
            pages.clip.forget_copied();
        }
    }

    pub fn activate_clip(&self) {
        if let Some(pages) = self.pages.get() {
            pages.clip.activate_selected();
        }
    }

    pub fn agents_changed(&self) {
        if let Some(pages) = self.pages.get()
            && self.shows(Page::Agents)
        {
            pages.agents.reload();
        }
    }

    pub fn media_changed(&self) {
        if let Some(pages) = self.pages.get()
            && self.shows(Page::Media)
        {
            pages.media.view.setNeedsDisplay(true);
        }
    }

    /// Loads a page again if it is on screen.
    pub fn page_changed(self: &Rc<Self>, page: Page) {
        if self.shows(page) {
            self.sync_page();
        }
    }

    pub fn focus_changed(&self) {
        if let Some(pages) = self.pages.get()
            && self.shows(Page::Focus)
        {
            pages.focus.redraw_timer();
        }
    }

    pub fn shelf_looked(&self) {
        if let Some(pages) = self.pages.get()
            && self.shows(Page::Shelf)
        {
            pages.shelf.show();
        }
    }

    pub fn shelf_thumbnail_ready(&self, path: &str) {
        if let Some(pages) = self.pages.get() {
            pages.shelf.thumbnail_ready(path);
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
        let (hidden, alpha) = (self.open.isHidden(), self.open.alphaValue());
        self.open.setHidden(false);
        self.open.setAlphaValue(1.0);
        // The black background belongs to a layer, so it is painted here under the drawing.
        images::view_png(path, &self.open, Rgba::BLACK);
        self.open.setHidden(hidden);
        self.open.setAlphaValue(alpha);
        self.is_open.set(was_open);
        self.sync_page();
    }

    /// Shows the name of a button as if the pointer rested on it.
    #[cfg(feature = "dev")]
    pub fn show_name(&self, button: Button) {
        self.pointed.set(Some(button));
        self.show_tip();
    }

    /// The name of a button, if one shows.
    #[cfg(feature = "dev")]
    pub fn shown_name(&self) -> Option<&'static str> {
        let button = self.pointed.get().filter(|_| !self.tip.isHidden())?;
        Some(self.button_name(button))
    }

    /// Whether a card of the clipboard page is marked as copied.
    #[cfg(feature = "dev")]
    pub fn shows_copied(&self) -> bool {
        self.pages
            .get()
            .is_some_and(|pages| pages.clip.shows_copied())
    }

    /// Writes a picture of the closed notch in front of a plain background.
    pub fn snapshot_closed(&self, path: &str) {
        const MARGIN: f64 = 16.0;
        let bounds = self.closed.bounds();
        let Some(cache) = self.closed.bitmapImageRepForCachingDisplayInRect(bounds) else {
            return;
        };
        self.closed
            .cacheDisplayInRect_toBitmapImageRep(bounds, &cache);
        let scale = cache.pixelsWide() as f64 / bounds.size.width;
        let height = bounds.size.height + MARGIN;
        // The outline counts from the bottom of the stage, and both hang from the top.
        let place = NSAffineTransform::initWithTransform(
            NSAffineTransform::alloc(),
            &NSAffineTransform::new(),
        );
        place.scaleBy(scale);
        place.translateXBy_yBy(0.0, height - self.geom.open_h());
        let shape = NSBezierPath::bezierPathWithCGPath(&self.target_shape());
        shape.transformUsingAffineTransform(&place);
        images::write_png(
            path,
            cache.pixelsWide(),
            (height * scale) as isize,
            |whole| {
                Rgba(0.4, 0.5, 0.68, 1.0).ns().setFill();
                NSBezierPath::fillRect(whole);
                Rgba::BLACK.ns().setFill();
                shape.fill();
                let top = rect(
                    0.0,
                    MARGIN * scale,
                    whole.size.width,
                    bounds.size.height * scale,
                );
                images::draw_over(&cache, top);
            },
        );
    }

    pub fn search_command(self: &Rc<Self>, selector: Sel) -> bool {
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

    pub fn button_rect(&self, button: Button) -> NSRect {
        let cy = self.geom.strip_h() / 2.0;
        let from_right = |i: f64| rect(OPEN_W - 38.0 - i * 30.0, cy - 12.0, 26.0, 24.0);
        match button {
            Button::Tab(page) => rect(12.0 + page as u8 as f64 * 34.0, cy - 12.0, 30.0, 24.0),
            Button::Pause => from_right(2.0),
            Button::Pin => from_right(1.0),
            Button::More => from_right(0.0),
        }
    }

    fn button_at(&self, p: NSPoint) -> Option<Button> {
        Page::ALL
            .map(Button::Tab)
            .into_iter()
            .chain([Button::Pause, Button::Pin, Button::More])
            .find(|button| self.is_open.get() && contains(self.button_rect(*button), p))
    }

    fn button_name(&self, button: Button) -> &'static str {
        match button {
            Button::Tab(page) => page.title(),
            Button::Pause if settings::get(Flag::Paused) => "Resume Capture",
            Button::Pause => "Pause Capture",
            Button::Pin if self.pinned.get() => "Unpin",
            Button::Pin => "Keep Open",
            Button::More => "More",
        }
    }

    /// The pointer is on a button of the bar, or on none. The name of the button appears after a
    /// moment, or at once if another one is showing.
    fn point_at(self: &Rc<Self>, button: Option<Button>) {
        if button == self.pointed.replace(button) {
            return;
        }
        self.open.setNeedsDisplay(true);
        let was_showing = !self.tip.isHidden();
        self.hide_tip();
        if button.is_none() {
            return;
        }
        if was_showing {
            self.show_tip();
            return;
        }
        let weak = Rc::downgrade(self);
        *self.tip_timer.borrow_mut() = Some(after(TIP_DWELL, move || {
            if let Some(n) = weak.upgrade() {
                n.show_tip();
            }
        }));
    }

    fn show_tip(&self) {
        let Some(button) = self.pointed.get().filter(|_| !self.menu_open.get()) else {
            return;
        };
        let r = self.button_rect(button);
        let w = TIP.width(self.button_name(button)) + 18.0;
        let x = r.origin.x + (r.size.width - w) / 2.0;
        self.tip.setFrame(rect(
            x.clamp(6.0, OPEN_W - 6.0 - w),
            self.geom.strip_h() + 2.0,
            w,
            22.0,
        ));
        self.tip.setNeedsDisplay(true);
        self.tip.setHidden(false);
    }

    fn hide_tip(&self) {
        self.tip.setHidden(true);
        if let Some(timer) = self.tip_timer.borrow_mut().take() {
            timer.invalidate();
        }
    }

    fn search_box(&self) -> NSRect {
        // The camera housing hides the middle of the bar, so nothing is placed there.
        let x = if self.geom.has_notch {
            OPEN_W / 2.0 + self.geom.notch_w / 2.0 + 10.0
        } else {
            OPEN_W / 2.0 + 100.0
        };
        let pause = self.button_rect(Button::Pause);
        rect(x, pause.origin.y, pause.origin.x - 8.0 - x, 24.0)
    }

    fn search_field_frame(&self) -> NSRect {
        let s = self.search_box();
        rect(
            s.origin.x + 22.0,
            s.origin.y + 4.0,
            s.size.width - 28.0,
            17.0,
        )
    }

    fn draw_bar(&self) {
        // The button under the pointer is a little brighter than the others.
        let faint = |button| {
            let pointed = self.pointed.get() == Some(button);
            Rgba::white(if pointed { 0.85 } else { 0.5 })
        };
        for page in Page::ALL {
            let (button, selected) = (Button::Tab(page), page == self.page.get());
            let r = self.button_rect(button);
            if selected {
                fill_rrect(r, 7.0, Rgba::white(0.16));
            }
            let color = if selected { Rgba::WHITE } else { faint(button) };
            draw_symbol(page.icon(), 12.5, color, r);
        }
        if self.page.get() == Page::Clipboard {
            let s = self.search_box();
            fill_rrect(s, 7.0, Rgba::white(0.09));
            draw_symbol(
                "magnifyingglass",
                11.0,
                Rgba::white(0.5),
                rect(s.origin.x + 4.0, s.origin.y, 18.0, s.size.height),
            );
        }
        let (icon, color) = if settings::get(Flag::Paused) {
            ("play.fill", crate::activity::ORANGE)
        } else {
            ("pause.fill", faint(Button::Pause))
        };
        draw_symbol(icon, 11.0, color, self.button_rect(Button::Pause));
        let (icon, color) = if self.pinned.get() {
            ("pin.fill", Rgba::WHITE)
        } else {
            ("pin", faint(Button::Pin))
        };
        draw_symbol(icon, 11.5, color, self.button_rect(Button::Pin));
        let more = self.button_rect(Button::More);
        draw_symbol("ellipsis", 12.0, faint(Button::More), more);
    }

    fn bar_click(self: &Rc<Self>, p: NSPoint) {
        let Some(button) = self.button_at(p) else {
            return;
        };
        self.hide_tip();
        match button {
            Button::Tab(page) => self.set_page(page),
            Button::Pause => {
                settings::set(Flag::Paused, !settings::get(Flag::Paused));
                app().settings_changed();
            }
            Button::Pin => {
                self.pinned.set(!self.pinned.get());
                self.open.setNeedsDisplay(true);
            }
            Button::More => {
                let menu = status::build_menu(self.mtm);
                // Any higher and macOS cuts the top of the menu off at the menu bar.
                let x = self.button_rect(Button::More).origin.x;
                let below = NSPoint::new(x, self.geom.strip_h() + 4.0);
                self.show_menu(menu, |menu| menu.popup_at(below, &self.open));
            }
        }
    }
}
