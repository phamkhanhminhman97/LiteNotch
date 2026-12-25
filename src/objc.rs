//! The three Objective-C classes the app defines, plus small AppKit helpers.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSBackingStoreType, NSBorderType, NSColor, NSDragOperation, NSDraggingContext, NSDraggingInfo,
    NSDraggingItem, NSDraggingSession, NSDraggingSource, NSEvent, NSEventModifierFlags,
    NSFocusRingType, NSFont, NSImage, NSPanel, NSPasteboardWriting, NSResponder, NSScreen,
    NSScrollElasticity, NSScrollView, NSTextField, NSTextView, NSTrackingArea,
    NSTrackingAreaOptions, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    NSArray, NSDate, NSDateFormatter, NSDistributedNotificationCenter, NSNotification,
    NSNotificationSuspensionBehavior, NSObject, NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes,
    NSString, NSTimer,
};

/// What another app, or this one, is dragging over a view.
pub type DragInfo = ProtocolObject<dyn NSDraggingInfo>;

/// Behaviour of a Canvas view. All methods run on the main thread.
#[allow(unused_variables)]
pub trait Handler {
    fn draw(&self, view: &Canvas, dirty: NSRect) {}
    fn mouse_down(&self, view: &Canvas, p: NSPoint, ev: &NSEvent) {}
    fn mouse_up(&self, view: &Canvas, p: NSPoint, ev: &NSEvent) {}
    fn mouse_dragged(&self, view: &Canvas, p: NSPoint, ev: &NSEvent) {}
    fn right_down(&self, view: &Canvas, p: NSPoint, ev: &NSEvent) {}
    fn mouse_moved(&self, view: &Canvas, p: NSPoint) {}
    fn mouse_entered(&self, view: &Canvas) {}
    fn mouse_exited(&self, view: &Canvas) {}
    /// Returns true when the handler consumed the scroll event.
    fn scroll(&self, view: &Canvas, ev: &NSEvent) -> bool {
        false
    }
    /// Whether the view takes keyboard focus.
    fn accepts_keys(&self) -> bool {
        false
    }
    /// Returns true when the handler consumed the key.
    fn key_down(&self, view: &Canvas, ev: &NSEvent) -> bool {
        false
    }
    /// Something is held over the view. Returns whether the view would take it.
    fn drag_over(&self, view: &Canvas, info: &DragInfo) -> bool {
        false
    }
    fn drag_left(&self, view: &Canvas) {}
    /// Something was let go over the view. Returns whether the view took it.
    fn dropped(&self, view: &Canvas, info: &DragInfo) -> bool {
        false
    }
    /// A drag that began in this view is over. Accepted tells whether some app took it.
    fn drag_ended(&self, view: &Canvas, accepted: bool) {}
    /// The pointer moved during a drag that began in this view.
    fn drag_moved(&self, view: &Canvas) {}
}

pub struct CanvasIvars {
    handler: RefCell<Option<Rc<dyn Handler>>>,
}

define_class!(
    // SAFETY: NSView allows subclassing, and Canvas does not implement Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LNCanvas"]
    #[ivars = CanvasIvars]
    pub struct Canvas;

    impl Canvas {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        // Lets the first click act even though the app is never active.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _ev: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            if let Some(h) = self.handler() {
                h.draw(self, dirty);
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, ev: &NSEvent) {
            if let Some(h) = self.handler() {
                h.mouse_down(self, self.point(ev), ev);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, ev: &NSEvent) {
            if let Some(h) = self.handler() {
                h.mouse_up(self, self.point(ev), ev);
            }
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, ev: &NSEvent) {
            if let Some(h) = self.handler() {
                h.right_down(self, self.point(ev), ev);
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, ev: &NSEvent) {
            if let Some(h) = self.handler() {
                h.mouse_dragged(self, self.point(ev), ev);
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, ev: &NSEvent) {
            if let Some(h) = self.handler() {
                h.mouse_moved(self, self.point(ev));
            }
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _ev: &NSEvent) {
            if let Some(h) = self.handler() {
                h.mouse_entered(self);
            }
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _ev: &NSEvent) {
            if let Some(h) = self.handler() {
                h.mouse_exited(self);
            }
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, ev: &NSEvent) {
            let handled = self.handler().is_some_and(|h| h.scroll(self, ev));
            if !handled {
                let _: () = unsafe { msg_send![super(self), scrollWheel: ev] };
            }
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            self.handler().is_some_and(|h| h.accepts_keys())
        }

        // AppKit asks this for a click, and by default gives the answer of acceptsFirstResponder. A
        // click on a tab or a button leaves the keyboard with the app in front. Text fields take it.
        #[unsafe(method(needsPanelToBecomeKey))]
        fn needs_panel_to_become_key(&self) -> bool {
            false
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, ev: &NSEvent) {
            let handled = self.handler().is_some_and(|h| h.key_down(self, ev));
            if !handled {
                let _: () = unsafe { msg_send![super(self), keyDown: ev] };
            }
        }

        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &DragInfo) -> NSDragOperation {
            self.drag_operation(info)
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, info: &DragInfo) -> NSDragOperation {
            self.drag_operation(info)
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, _info: Option<&DragInfo>) {
            if let Some(h) = self.handler() {
                h.drag_left(self);
            }
        }

        // Not every drag that enters also exits, for example when it is cancelled over the view.
        #[unsafe(method(draggingEnded:))]
        fn dragging_ended_here(&self, _info: &DragInfo) {
            if let Some(h) = self.handler() {
                h.drag_left(self);
            }
        }

        // Without this, AppKit repeats draggingUpdated while the pointer stands still.
        #[unsafe(method(wantsPeriodicDraggingUpdates))]
        fn wants_periodic_dragging_updates(&self) -> bool {
            false
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, info: &DragInfo) -> bool {
            self.handler().is_some_and(|h| h.dropped(self, info))
        }
    }

    unsafe impl NSObjectProtocol for Canvas {}

    unsafe impl NSDraggingSource for Canvas {
        // Copy only, so dropping a file in Finder never moves the original away.
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn source_operation_mask(
            &self,
            _session: &NSDraggingSession,
            _context: NSDraggingContext,
        ) -> NSDragOperation {
            NSDragOperation::Copy
        }

        #[unsafe(method(draggingSession:movedToPoint:))]
        fn dragging_moved(&self, _session: &NSDraggingSession, _point: NSPoint) {
            if let Some(h) = self.handler() {
                h.drag_moved(self);
            }
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn dragging_ended(
            &self,
            _session: &NSDraggingSession,
            _point: NSPoint,
            operation: NSDragOperation,
        ) {
            if let Some(h) = self.handler() {
                h.drag_ended(self, operation != NSDragOperation::None);
            }
        }
    }
);

impl Canvas {
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(CanvasIvars {
            handler: RefCell::new(None),
        });
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    pub fn set_handler(&self, handler: Rc<dyn Handler>) {
        *self.ivars().handler.borrow_mut() = Some(handler);
    }

    /// Delivers enter, exit and move events even while another app is active.
    pub fn track_mouse(&self) {
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                self.bounds(),
                options,
                Some(self),
                None,
            )
        };
        self.addTrackingArea(&area);
    }

    // The clone ends the borrow before the handler runs, so handlers may replace themselves.
    fn handler(&self) -> Option<Rc<dyn Handler>> {
        self.ivars().handler.borrow().clone()
    }

    fn point(&self, ev: &NSEvent) -> NSPoint {
        self.convertPoint_fromView(ev.locationInWindow(), None)
    }

    fn drag_operation(&self, info: &DragInfo) -> NSDragOperation {
        if self.handler().is_some_and(|h| h.drag_over(self, info)) {
            NSDragOperation::Copy
        } else {
            NSDragOperation::None
        }
    }

    /// Starts dragging objects out of this view. The event is the mouse drag that began it, and
    /// each object comes with the picture and the frame it has in the view.
    pub fn drag_out(&self, ev: &NSEvent, objects: Vec<DragObject>) {
        let items: Vec<Retained<NSDraggingItem>> = objects
            .into_iter()
            .map(|object| {
                let item = NSDraggingItem::initWithPasteboardWriter(
                    NSDraggingItem::alloc(),
                    &object.writer,
                );
                let picture: &AnyObject = &object.picture;
                unsafe { item.setDraggingFrame_contents(object.frame, Some(picture)) };
                item
            })
            .collect();
        if !items.is_empty() {
            self.beginDraggingSessionWithItems_event_source(
                &NSArray::from_retained_slice(&items),
                ev,
                ProtocolObject::from_ref(self),
            );
        }
    }

    /// What the view shows inside r, as an image.
    pub fn picture(&self, r: NSRect) -> Option<Retained<NSImage>> {
        let rep = self.bitmapImageRepForCachingDisplayInRect(r)?;
        self.cacheDisplayInRect_toBitmapImageRep(r, &rep);
        let image = NSImage::initWithSize(NSImage::alloc(), r.size);
        image.addRepresentation(&rep);
        Some(image)
    }
}

pub struct DragObject {
    pub writer: Retained<ProtocolObject<dyn NSPasteboardWriting>>,
    pub picture: Retained<NSImage>,
    pub frame: NSRect,
}

define_class!(
    // SAFETY: NSPanel allows subclassing, and Panel does not implement Drop.
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LNPanel"]
    pub struct Panel;

    impl Panel {
        // Borderless windows refuse key status by default, which would block typing in the search
        // field.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            crate::app::app().takes_keys(self)
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }

        // AppKit would push a window that reaches over the top edge back onto the screen.
        #[unsafe(method(constrainFrameRect:toScreen:))]
        fn constrain_frame(&self, frame: NSRect, _screen: Option<&NSScreen>) -> NSRect {
            frame
        }

        // Command-C, Command-V and the like come from the main menu, which works only for the app in
        // front. This panel takes keys while another app is, so it passes them to its text field.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, ev: &NSEvent) -> bool {
            let key = ev
                .charactersIgnoringModifiers()
                .map(|s| s.to_string().to_lowercase());
            let flags = ev.modifierFlags();
            let action = match key.as_deref() {
                _ if !flags.contains(NSEventModifierFlags::Command) => None,
                Some("a") => Some(sel!(selectAll:)),
                Some("c") => Some(sel!(copy:)),
                Some("v") => Some(sel!(paste:)),
                Some("x") => Some(sel!(cut:)),
                Some("z") if flags.contains(NSEventModifierFlags::Shift) => Some(sel!(redo:)),
                Some("z") => Some(sel!(undo:)),
                _ => None,
            };
            if let (Some(action), Some(responder)) = (action, self.firstResponder())
                && unsafe { responder.tryToPerform_with(action, None) }
            {
                true
            } else {
                unsafe { msg_send![super(self), performKeyEquivalent: ev] }
            }
        }
    }
);

impl Panel {
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        unsafe {
            msg_send![
                Self::alloc(mtm),
                initWithContentRect: frame,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        }
    }
}

type Action = Box<dyn Fn(Option<&AnyObject>)>;
type TextChanged = Box<dyn Fn()>;
type TextCommand = Box<dyn Fn(Sel) -> bool>;

pub struct TargetIvars {
    action: Action,
    text_changed: Option<TextChanged>,
    text_command: Option<TextCommand>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and Target does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LNTarget"]
    #[ivars = TargetIvars]
    pub struct Target;

    impl Target {
        #[unsafe(method(fire:))]
        fn fire(&self, sender: Option<&AnyObject>) {
            (self.ivars().action)(sender);
        }

        #[unsafe(method(controlTextDidChange:))]
        fn control_text_did_change(&self, _note: &NSNotification) {
            if let Some(f) = &self.ivars().text_changed {
                f();
            }
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn control_do_command(&self, _control: &AnyObject, _text: &NSTextView, sel: Sel) -> bool {
            match &self.ivars().text_command {
                Some(f) => f(sel),
                None => false,
            }
        }

        // As the delegate of a sharing service, the action runs once its window is gone.
        #[unsafe(method(sharingService:didShareItems:))]
        fn did_share(&self, _service: &AnyObject, _items: &NSArray) {
            (self.ivars().action)(None);
        }

        #[unsafe(method(sharingService:didFailToShareItems:error:))]
        fn did_not_share(&self, _service: &AnyObject, _items: &NSArray, _error: &AnyObject) {
            (self.ivars().action)(None);
        }
    }
);

impl Target {
    /// Target for the selector fire: on menu items and controls.
    pub fn new(mtm: MainThreadMarker, action: impl Fn() + 'static) -> Retained<Self> {
        Self::build(mtm, Box::new(move |_| action()), None, None)
    }

    /// Text field delegate. The command closure returns true when it handled the key.
    pub fn text_delegate(
        mtm: MainThreadMarker,
        changed: impl Fn() + 'static,
        command: impl Fn(Sel) -> bool + 'static,
    ) -> Retained<Self> {
        Self::build(
            mtm,
            Box::new(|_| {}),
            Some(Box::new(changed)),
            Some(Box::new(command)),
        )
    }

    fn build(
        mtm: MainThreadMarker,
        action: Action,
        text_changed: Option<TextChanged>,
        text_command: Option<TextCommand>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetIvars {
            action,
            text_changed,
            text_command,
        });
        unsafe { msg_send![super(this), init] }
    }
}

pub fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

/// A Unix time in the local time zone, in the format of NSDateFormatter, for example "HH:mm".
pub fn local_time(unix: f64, format: &str) -> String {
    let formatter = NSDateFormatter::new();
    formatter.setDateFormat(Some(&ns(format)));
    let date = NSDate::dateWithTimeIntervalSince1970(unix);
    formatter.stringFromDate(&date).to_string()
}

/// Scrolls a view that is larger than the frame in one direction, without showing scroll bars.
pub fn scroll_view(
    mtm: MainThreadMarker,
    frame: NSRect,
    content: &NSView,
    sideways: bool,
) -> Retained<NSScrollView> {
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
    scroll.setDrawsBackground(false);
    scroll.setBorderType(NSBorderType::NoBorder);
    scroll.setHasHorizontalScroller(false);
    scroll.setHasVerticalScroller(false);
    if sideways {
        scroll.setHorizontalScrollElasticity(NSScrollElasticity::Allowed);
        scroll.setVerticalScrollElasticity(NSScrollElasticity::None);
    } else {
        scroll.setHorizontalScrollElasticity(NSScrollElasticity::None);
    }
    scroll.setDocumentView(Some(content));
    scroll
}

/// A one-line text field without a frame, drawn over whatever background the page paints.
pub fn text_field(mtm: MainThreadMarker, placeholder: &str) -> Retained<NSTextField> {
    let field = NSTextField::new(mtm);
    field.setBezeled(false);
    field.setBordered(false);
    field.setDrawsBackground(false);
    field.setFocusRingType(NSFocusRingType::None);
    field.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    field.setTextColor(Some(&NSColor::whiteColor()));
    field.setPlaceholderString(Some(&ns(placeholder)));
    field.setUsesSingleLineMode(true);
    field
}

/// Runs f for every post of a distributed notification, for the life of the process. macOS holds
/// such posts back from an app that is not active, which this one never is, unless the observer
/// asks for them at once.
pub fn on_distributed(mtm: MainThreadMarker, name: &str, f: impl Fn(&NSNotification) + 'static) {
    let action = move |sender: Option<&AnyObject>| {
        if let Some(note) = sender.and_then(|s| s.downcast_ref::<NSNotification>()) {
            f(note);
        }
    };
    let target = Target::build(mtm, Box::new(action), None, None);
    unsafe {
        NSDistributedNotificationCenter::defaultCenter()
            .addObserver_selector_name_object_suspensionBehavior(
                &target,
                sel!(fire:),
                Some(&ns(name)),
                None,
                NSNotificationSuspensionBehavior::DeliverImmediately,
            );
    }
    std::mem::forget(target);
}

/// One-shot or repeating timer on the main run loop. Invalidate it to cancel.
pub fn timer(seconds: f64, repeats: bool, f: impl Fn() + 'static) -> Retained<NSTimer> {
    let block = RcBlock::new(move |_: NonNull<NSTimer>| f());
    let t = unsafe { NSTimer::timerWithTimeInterval_repeats_block(seconds, repeats, &block) };
    // Lets the system batch this wakeup with others, by an amount nobody notices.
    t.setTolerance((seconds * 0.2).min(1.0));
    // In the default mode alone, timers would stand still while a menu is open.
    unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&t, NSRunLoopCommonModes) };
    t
}

pub fn after(seconds: f64, f: impl Fn() + 'static) -> Retained<NSTimer> {
    timer(seconds, false, f)
}
