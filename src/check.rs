//! "lite-notch check" goes through what people do with the panel and says what went wrong. Stand-ins
//! take the place of the pointer, the keyboard, the clipboard and the other apps (see desk.rs), and
//! no window appears, so it can run while someone uses the Mac.

use std::cell::Cell;
use std::rc::Rc;

use objc2::rc::{Retained, autoreleasepool};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventMask, NSEventModifierFlags,
    NSEventType, NSPasteboardTypeString, NSScrollView,
};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSPoint, NSRect};

use crate::activity::Activity;
use crate::app::{self, app, now};
use crate::card::{Act, CARD_H, Card};
use crate::classify::{Kind, content_hash};
use crate::desk::{self, stand_in};
use crate::draw::{Rgba, rect};
use crate::focus::Run;
use crate::notch::{Button, Geom, Notch, OPEN_W, Page};
use crate::objc::ns;
use crate::sample;
use crate::settings::{self, Flag, Number};
use crate::status;
use crate::store::NewItem;

const COMMAND: NSEventModifierFlags = NSEventModifierFlags::Command;
/// Longer than any animation, and than the wait before the panel opens or closes.
const MOMENT: f64 = 0.6;
/// Processes that do not exist, for apps that come to the front.
const EDITOR: i32 = 1_000_001;
const BROWSER: i32 = 1_000_002;

pub fn run() {
    let mtm = MainThreadMarker::new().expect("must start on the main thread");
    let home = sample::sandbox("check");
    stand_in::turn_on();
    NSApplication::sharedApplication(mtm)
        .setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    let app = app::create(mtm).expect("a new store");
    // With the permission of the terminal, a paste would reach the app that someone works in.
    settings::set(Flag::PasteOnClick, false);
    let main = app.add_notch(sample::GEOM);
    let side = app.add_notch(Geom {
        screen: rect(1728.0, 0.0, 1920.0, 1080.0),
        notch_w: 184.0,
        notch_h: 30.0,
        has_notch: false,
    });
    let check = Check {
        main,
        side,
        steps: Cell::new(0),
        failed: Cell::new(0),
    };
    let scenes: [(&str, Scene); 14] = [
        ("The pointer opens and closes the panel", Check::pointer),
        ("A card has a button", Check::card_button),
        (
            "A click opens the page of what the notch shows",
            Check::pages,
        ),
        ("Buttons tell their names", Check::names),
        ("The pin keeps the panel open", Check::pin),
        ("The pin outlives the keyboard", Check::pin_and_keyboard),
        ("The pin outlives a locked Mac", Check::pin_and_lock),
        (
            "An alert is seen once the panel closes",
            Check::alert_under_panel,
        ),
        (
            "A pinned panel does not hold up the other display",
            Check::alert_on_the_other_display,
        ),
        ("The menu of the panel opens the clipboard", Check::menu),
        ("A new clip does not move the selection", Check::selection),
        ("A promised file never comes", Check::broken_promise),
        ("The settings window changes settings", Check::settings),
        ("The right app comes back to the front", Check::front),
    ];
    for (name, scene) in scenes {
        println!("{name}");
        check.reset();
        scene(&check);
    }
    let _ = std::fs::remove_dir_all(home);
    let (steps, failed) = (check.steps.get(), check.failed.get());
    println!("{steps} steps, {failed} failed");
    std::process::exit(i32::from(failed > 0));
}

/// Lets timers, animations and posted events run.
fn wait(seconds: f64) {
    let application = NSApplication::sharedApplication(app().mtm);
    let until = NSDate::dateWithTimeIntervalSinceNow(seconds);
    autoreleasepool(|_| {
        while until.timeIntervalSinceNow() > 0.0 {
            let mode = unsafe { NSDefaultRunLoopMode };
            let event = application.nextEventMatchingMask_untilDate_inMode_dequeue(
                NSEventMask::Any,
                Some(&until),
                mode,
                true,
            );
            if let Some(event) = event {
                application.sendEvent(&event);
            }
        }
    });
}

fn key(code: u16, letter: &str, flags: NSEventModifierFlags) -> Retained<NSEvent> {
    NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::ZERO, flags, 0.0, 0, None, &ns(letter), &ns(letter), false, code,
    )
    .expect("a key event")
}

fn middle(r: NSRect) -> NSPoint {
    NSPoint::new(
        r.origin.x + r.size.width / 2.0,
        r.origin.y + r.size.height / 2.0,
    )
}

/// A point of the panel in global coordinates. It counts from the top left of the open panel.
fn on(notch: &Notch, p: NSPoint) -> NSPoint {
    let screen = notch.geom.screen;
    NSPoint::new(
        screen.origin.x + (screen.size.width - OPEN_W) / 2.0 + p.x,
        screen.origin.y + screen.size.height - p.y,
    )
}

/// The middle of the closed notch.
fn on_notch(notch: &Notch) -> NSPoint {
    on(notch, NSPoint::new(OPEN_W / 2.0, 10.0))
}

fn on_button(notch: &Notch, button: Button) -> NSPoint {
    on(notch, middle(notch.button_rect(button)))
}

fn on_card_button(notch: &Notch) -> Option<NSPoint> {
    let activity = app().activities.current()?;
    let card = activity.shown_card()?;
    let width = card.width().max(notch.geom.notch_w);
    let x = (OPEN_W - width) / 2.0;
    let frame = rect(x, notch.geom.notch_h, width, CARD_H);
    Some(on(notch, middle(card.button_rect(frame)?)))
}

fn mouse(notch: &Notch, kind: NSEventType, p: NSPoint) -> Retained<NSEvent> {
    let frame = notch.panel.frame();
    let local = NSPoint::new(p.x - frame.origin.x, p.y - frame.origin.y);
    NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        kind, local, NSEventModifierFlags::empty(), 0.0, notch.panel.windowNumber(), None, 0, 1, 1.0,
    )
    .expect("a mouse event")
}

fn move_to(notch: &Notch, p: NSPoint) {
    stand_in::set_pointer(p);
    let root = notch.panel.contentView().expect("a view");
    root.mouseMoved(&mouse(notch, NSEventType::MouseMoved, p));
}

fn leave(notch: &Notch) {
    let away = NSPoint::new(5.0, 5.0);
    stand_in::set_pointer(away);
    let root = notch.panel.contentView().expect("a view");
    root.mouseExited(&mouse(notch, NSEventType::MouseMoved, away));
}

/// Presses the view under the point. The window itself is left out, because it would come forward.
fn click(notch: &Notch, p: NSPoint) {
    move_to(notch, p);
    let down = mouse(notch, NSEventType::LeftMouseDown, p);
    let root = notch.panel.contentView().expect("a view");
    if let Some(view) = root.hitTest(down.locationInWindow()) {
        view.mouseDown(&down);
        view.mouseUp(&mouse(notch, NSEventType::LeftMouseUp, p));
    }
}

fn card(page: Page) -> Activity {
    Activity::new("timer", Rgba::WHITE, "Focus")
        .on(page)
        .with(Card::new("Break is over", "Session 2 of 4 is next").button("Start", Act::StartFocus))
}

fn has_card() -> bool {
    let current = app().activities.current();
    current.is_some_and(|a| a.shown_card().is_some())
}

fn clip(text: &str, ago: f64) {
    let item = NewItem {
        kind: Kind::Text,
        ts: now() - ago,
        app_id: "",
        app_name: "",
        text,
        search: text,
        hash: content_hash(Kind::Text as u8, text.as_bytes()),
        bytes: text.len() as i64,
        rtf: None,
        html: None,
    };
    app().store.insert(&item).expect("a clip in the store");
}

fn copied() -> String {
    let text = desk::pasteboard().stringForType(unsafe { NSPasteboardTypeString });
    text.map(|s| s.to_string()).unwrap_or_default()
}

type Scene = fn(&Check);

struct Check {
    /// The notch of the main display.
    main: Rc<Notch>,
    /// The notch of a second display.
    side: Rc<Notch>,
    steps: Cell<u32>,
    failed: Cell<u32>,
}

impl Check {
    fn that(&self, what: &str, ok: bool) {
        self.steps.set(self.steps.get() + 1);
        if !ok {
            self.failed.set(self.failed.get() + 1);
        }
        println!("  {} {what}", if ok { "ok  " } else { "FAIL" });
    }

    fn reset(&self) {
        for notch in [&self.main, &self.side] {
            notch.close();
            leave(notch);
        }
        app().focus.stop();
        app().activities.clear();
        wait(MOMENT);
    }

    fn height(&self) -> f64 {
        self.main.panel.frame().size.height
    }

    fn pointer(&self) {
        let notch = &self.main;
        notch.set_page(Page::Media);
        move_to(notch, on_notch(notch));
        wait(0.1);
        self.that("a passing pointer opens nothing", !notch.is_open());
        wait(MOMENT);
        self.that(
            "a resting one opens the page used last",
            notch.shows(Page::Media),
        );
        self.that(
            "and leaves the keyboard alone",
            !desk::has_keyboard(&notch.panel),
        );
        leave(notch);
        wait(MOMENT);
        self.that("the panel closes when it leaves", !notch.is_open());
    }

    fn card_button(&self) {
        let notch = &self.main;
        let closed = self.height();
        app().activities.alert(card(Page::Focus), 1.0);
        wait(MOMENT);
        self.that(
            "the notch grows by the card",
            self.height() == closed + CARD_H,
        );
        let button = on_card_button(notch).expect("a button");
        move_to(notch, button);
        wait(2.0);
        self.that("the card stays under the pointer", has_card());
        self.that(
            "the pointer does not open the panel there",
            !notch.is_open(),
        );
        click(notch, button);
        wait(MOMENT);
        let run = app().focus.clock().run;
        self.that(
            "the button starts the timer",
            matches!(run, Run::Running { .. }),
        );
        self.that("the card is gone", !has_card());
        self.that("the panel stays closed", !notch.is_open());
        self.that("the notch has its old size", self.height() == closed);

        settings::set(Flag::Cards, false);
        app().activities.alert(card(Page::Focus), 0.5);
        wait(MOMENT);
        self.that(
            "without cards only the label shows",
            self.height() == closed,
        );
        settings::set(Flag::Cards, true);
    }

    fn pages(&self) {
        let notch = &self.main;
        notch.set_page(Page::Media);
        app().focus.toggle();
        move_to(notch, on_notch(notch));
        wait(MOMENT);
        self.that(
            "a running timer does not change the page",
            notch.shows(Page::Media),
        );
        leave(notch);
        wait(1.0);
        click(notch, on_notch(notch));
        self.that(
            "a click opens the page of the timer",
            notch.shows(Page::Focus),
        );
        self.reset();

        app().activities.alert(card(Page::Agents), 3.0);
        wait(MOMENT);
        let button = on_card_button(notch).expect("a button");
        click(notch, NSPoint::new(button.x - 150.0, button.y));
        self.that(
            "a click beside the button opens the page",
            notch.shows(Page::Agents),
        );
        self.that("and takes the card away", !has_card());
        self.reset();

        notch.set_page(Page::Media);
        app().confirm_copy();
        move_to(notch, on_notch(notch));
        wait(MOMENT);
        self.that(
            "after a copy the clipboard opens",
            notch.shows(Page::Clipboard),
        );
    }

    fn names(&self) {
        let notch = &self.main;
        notch.open(false);
        wait(MOMENT);
        move_to(notch, on_button(notch, Button::Tab(Page::Shelf)));
        wait(0.2);
        self.that("not at once", notch.shown_name().is_none());
        wait(MOMENT);
        self.that("after a moment", notch.shown_name() == Some("Shelf"));
        move_to(notch, on_button(notch, Button::Pin));
        self.that(
            "the next one at once",
            notch.shown_name() == Some("Keep Open"),
        );
        move_to(notch, on(notch, NSPoint::new(350.0, 120.0)));
        self.that("none off the buttons", notch.shown_name().is_none());
    }

    fn pin(&self) {
        let notch = &self.main;
        notch.open(false);
        wait(MOMENT);
        click(notch, on_button(notch, Button::Pin));
        leave(notch);
        wait(1.0);
        self.that("the panel stays without the pointer", notch.is_open());
        click(notch, on_button(notch, Button::Tab(Page::System)));
        self.that("tabs work", notch.shows(Page::System));
        app().hotkey_pressed();
        self.that(
            "the shortcut takes the keyboard",
            desk::has_keyboard(&notch.panel),
        );
        self.that("and shows the clipboard", notch.shows(Page::Clipboard));
        self.that("a copy gives it back", notch.return_keyboard());
        self.that("and the panel stays", notch.is_open());
        click(notch, on_button(notch, Button::Pin));
        leave(notch);
        wait(1.0);
        self.that("without the pin the panel closes", !notch.is_open());
        app().hotkey_pressed();
        app().hotkey_pressed();
        self.that("the shortcut closes what it opened", !notch.is_open());
    }

    fn pin_and_keyboard(&self) {
        let notch = &self.main;
        stand_in::set_pointer(on_notch(notch));
        app().hotkey_pressed();
        wait(MOMENT);
        leave(notch);
        wait(1.0);
        self.that(
            "a panel with the keyboard ignores the pointer",
            notch.is_open(),
        );
        click(notch, on_button(notch, Button::Pin));
        leave(notch);
        stand_in::lose_keyboard(&notch.panel);
        wait(1.0);
        self.that(
            "the pinned panel stays when another app is clicked",
            notch.is_open(),
        );
        click(notch, on_button(notch, Button::Pin));
        leave(notch);
        wait(1.0);
        self.that(
            "without the pin it follows the pointer again",
            !notch.is_open(),
        );

        app().hotkey_pressed();
        stand_in::lose_keyboard(&notch.panel);
        self.that(
            "an unpinned one closes when another app is clicked",
            !notch.is_open(),
        );
    }

    fn pin_and_lock(&self) {
        let notch = &self.main;
        clip("a clip to copy", 0.0);
        stand_in::set_pointer(on_notch(notch));
        app().hotkey_pressed();
        wait(MOMENT);
        click(notch, on_button(notch, Button::Pin));
        app().presence.pretend_locked();
        self.that("the panel stays", notch.is_open());
        self.that("without the keyboard", !desk::has_keyboard(&notch.panel));
        app().presence.someone_is_here();
        leave(notch);
        wait(1.0);
        self.that("and stays afterwards", notch.is_open());

        click(notch, on(notch, NSPoint::new(80.0, 120.0)));
        self.that("a click marks the card as copied", notch.shows_copied());
        wait(3.5);
        self.that("for a while", !notch.shows_copied());
        click(notch, on_button(notch, Button::Pin));

        notch.open(false);
        app().presence.pretend_locked();
        self.that("an unpinned panel closes", !notch.is_open());
        app().presence.someone_is_here();
    }

    fn broken_promise(&self) {
        let folder = app::data_dir().join("shelf/1-0");
        std::fs::create_dir_all(&folder).expect("a folder on the shelf");
        app().shelf.received(None);
        self.that("its folder goes", !folder.exists());
        let shown = app().activities.current();
        self.that(
            "the notch tells",
            shown.is_some_and(|a| a.label == "Not saved"),
        );
    }

    fn alert_under_panel(&self) {
        // The second display would show it.
        self.side.open(false);
        for (left, after) in [("long before", 2.0), ("just before", 0.9)] {
            self.main.open(false);
            app().activities.alert(card(Page::Agents), 1.0);
            wait(after);
            self.main.close();
            wait(2.5);
            let what = format!("one that ran out {left} the panel closed");
            self.that(&format!("{what} shows for a while"), has_card());
            wait(1.5);
            self.that(&format!("{what} ends"), !has_card());
        }
    }

    fn alert_on_the_other_display(&self) {
        let notch = &self.main;
        notch.open(false);
        wait(MOMENT);
        click(notch, on_button(notch, Button::Pin));
        leave(notch);
        app().activities.alert(card(Page::Agents), 1.0);
        wait(MOMENT);
        self.that("the card shows there", has_card());
        wait(1.0);
        self.that("and ends on time", !has_card());
        let volume = Activity::gauge("speaker.wave.2.fill", "62%", 0.62);
        app().activities.flash(volume.clone(), 0.5);
        let shown = app().activities.current();
        self.that("so the volume can show", shown == Some(volume));
    }

    fn menu(&self) {
        let notch = &self.main;
        notch.set_page(Page::Agents);
        stand_in::set_pointer(on_notch(notch));
        notch.open(false);
        wait(MOMENT);
        let menu = status::build_menu(app().mtm);
        let first = menu
            .menu
            .itemAtIndex(0)
            .map(|item| item.title().to_string());
        self.that(
            "it begins with Open Clipboard",
            first.is_some_and(|t| t.starts_with("Open Clipboard")),
        );
        notch.track_menu(|| menu.menu.performActionForItemAtIndex(0));
        wait(MOMENT);
        self.that("the clipboard shows", notch.shows(Page::Clipboard));
        self.that("ready to search", desk::has_keyboard(&notch.panel));
    }

    fn selection(&self) {
        let notch = &self.main;
        for i in 0..40 {
            clip(&format!("clip {i}"), 100.0 + f64::from(i));
        }
        stand_in::set_pointer(on_notch(notch));
        app().hotkey_pressed();
        wait(MOMENT);
        for _ in 0..3 {
            notch.search_command(sel!(moveRight:));
        }
        clip("from another device", 0.0);
        app().clipboard_changed();
        notch.search_command(sel!(insertNewline:));
        let text = copied();
        self.that(
            &format!("Return copies the chosen clip, here {text:?}"),
            text == "clip 2",
        );
        self.reset();

        app().hotkey_pressed();
        wait(MOMENT);
        let root = notch.panel.contentView().expect("a view");
        let place = on(notch, NSPoint::new(200.0, 140.0));
        let place = mouse(notch, NSEventType::MouseMoved, place).locationInWindow();
        let strip: Option<Retained<NSScrollView>> = root
            .hitTest(place)
            .and_then(|view| view.enclosingScrollView());
        let strip = strip.expect("the cards").contentView();
        strip.scrollToPoint(NSPoint::new(3000.0, 0.0));
        clip("one more", 0.0);
        app().clipboard_changed();
        let x = strip.documentVisibleRect().origin.x;
        self.that("the strip stays where it was scrolled to", x == 3000.0);
    }

    fn settings(&self) {
        let window = &app().settings_window;
        window.show();
        wait(0.2);
        self.that("it opens", window.is_open());
        window.press("Open when the pointer rests on the notch");
        self.that("a switch turns off", !settings::get(Flag::HoverOpen));
        window.press("Open when the pointer rests on the notch");
        self.that("and on", settings::get(Flag::HoverOpen));
        window.choose("Focus session", "45 min");
        let minutes = settings::number(Number::FocusMinutes);
        self.that("a menu sets a number", minutes == 45);
        self.that("the timer follows", app().focus.clock().plan.focus == 45);
        settings::set_number(Number::FocusMinutes, 35);
        app().focus.plan_changed();
        self.that(
            "the menu follows the panel",
            window.title("Focus session") == "35 min",
        );
        settings::set_number(Number::FocusMinutes, 40);
        window.choose("Focus session", "45 min");
        let minutes = settings::number(Number::FocusMinutes);
        self.that("and gives what it shows", minutes == 45);

        let application = NSApplication::sharedApplication(app().mtm);
        let shortcut = "Keyboard shortcut";
        window.press(shortcut);
        self.that(
            "the shortcut waits for keys",
            window.title(shortcut).starts_with("Type"),
        );
        let option = NSEventModifierFlags::Option;
        application.postEvent_atStart(&key(40, "k", COMMAND | option), true);
        wait(0.2);
        // Only a test registers it, and gives it back at once.
        app().hotkey.unregister();
        self.that(
            "and takes them",
            window.title(shortcut) == "\u{2325}\u{2318}K",
        );
        window.press(shortcut);
        application.postEvent_atStart(&key(53, "\u{1b}", NSEventModifierFlags::empty()), true);
        wait(0.2);
        self.that(
            "Escape keeps the old one",
            window.title(shortcut) == "\u{2325}\u{2318}K",
        );

        let menu = application.mainMenu();
        let closed = menu.is_some_and(|m| m.performKeyEquivalent(&key(13, "w", COMMAND)));
        wait(0.2);
        self.that("Command-W closes it", closed && !window.is_open());
        self.that("the main menu is gone", application.mainMenu().is_none());
    }

    fn front(&self) {
        let window = &app().settings_window;
        stand_in::set_front(EDITOR);
        window.show();
        wait(0.2);
        self.that(
            "the settings window comes to the front",
            desk::is_in_front(app().mtm),
        );
        window.close();
        wait(0.2);
        self.that("the app from before returns", stand_in::front() == EDITOR);

        window.show();
        stand_in::set_front(BROWSER);
        window.show();
        window.close();
        wait(0.2);
        self.that(
            "after a change it is the app used last",
            stand_in::front() == BROWSER,
        );

        window.show();
        stand_in::set_front(EDITOR);
        window.close();
        wait(0.2);
        self.that(
            "an app that is in front stays there",
            stand_in::front() == EDITOR,
        );
    }
}
