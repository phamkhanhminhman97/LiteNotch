//! The three Objective-C classes the app defines, plus small AppKit helpers.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSEvent, NSPanel, NSResponder, NSTextView, NSTrackingArea,
    NSTrackingAreaOptions, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSNotification, NSObject, NSPoint, NSRect, NSString, NSTimer};

/// Behaviour of a Canvas view. All methods run on the main thread.
#[allow(unused_variables)]
pub trait Handler {
    fn draw(&self, view: &Canvas, dirty: NSRect) {}
    fn mouse_down(&self, view: &Canvas, p: NSPoint, ev: &NSEvent) {}
    fn mouse_up(&self, view: &Canvas, p: NSPoint, ev: &NSEvent) {}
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

        #[unsafe(method(keyDown:))]
        fn key_down(&self, ev: &NSEvent) {
            let handled = self.handler().is_some_and(|h| h.key_down(self, ev));
            if !handled {
                let _: () = unsafe { msg_send![super(self), keyDown: ev] };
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
}

define_class!(
    // SAFETY: NSPanel allows subclassing, and Panel does not implement Drop.
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LNPanel"]
    pub struct Panel;

    impl Panel {
        // Borderless windows refuse key status by default, which would block typing in the search field.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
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

type Action = Box<dyn Fn()>;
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
        fn fire(&self, _sender: Option<&AnyObject>) {
            (self.ivars().action)();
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
    }
);

impl Target {
    /// Target for the selector fire: on menu items and controls.
    pub fn new(mtm: MainThreadMarker, action: impl Fn() + 'static) -> Retained<Self> {
        Self::build(mtm, Box::new(action), None, None)
    }

    /// Text field delegate. The command closure returns true when it handled the key.
    pub fn text_delegate(
        mtm: MainThreadMarker,
        changed: impl Fn() + 'static,
        command: impl Fn(Sel) -> bool + 'static,
    ) -> Retained<Self> {
        Self::build(
            mtm,
            Box::new(|| {}),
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

/// One-shot or repeating timer on the main run loop. Invalidate it to cancel.
pub fn timer(seconds: f64, repeats: bool, f: impl Fn() + 'static) -> Retained<NSTimer> {
    let block = RcBlock::new(move |_: NonNull<NSTimer>| f());
    let t =
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, repeats, &block) };
    // Lets the system batch this wakeup with others.
    t.setTolerance(seconds * 0.2);
    t
}

pub fn after(seconds: f64, f: impl Fn() + 'static) -> Retained<NSTimer> {
    timer(seconds, false, f)
}
