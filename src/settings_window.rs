//! The settings window. It holds the system's own controls, on pages that draw their rows.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSAccessibility, NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua,
    NSApplication, NSBeep, NSButton, NSControl, NSControlSize, NSControlStateValueOff,
    NSControlStateValueOn, NSEvent, NSEventMask, NSImage, NSPopUpButton, NSSwitch,
    NSTabViewController, NSTabViewControllerTabStyle, NSTabViewItem, NSViewController, NSWindow,
    NSWindowDidBecomeKeyNotification, NSWindowDidResignKeyNotification, NSWindowStyleMask,
    NSWindowWillCloseNotification, NSWorkspace,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSRect, NSURL};

use crate::app::{app, data_dir, is_sample};
use crate::clipboard;
use crate::desk;
use crate::draw::{Rgba, Text, Weight, draw_image, fill_rrect, rect};
use crate::hotkey;
use crate::menu::Menu;
use crate::objc::{Canvas, Handler, Target, after, ns};
use crate::settings::{self, Flag, Number};
use crate::status;

const CHANGES: &str = "https://github.com/phamkhanhminhman97/LiteNotch/blob/main/CHANGELOG.md";
const WIDTH: f64 = 560.0;
const HEIGHT: f64 = 436.0;
const PAD: f64 = 20.0;
const TOP: f64 = 18.0;
/// Room for the icon and the version.
const ABOUT_TOP: f64 = 112.0;
const TITLE_H: f64 = 22.0;
const GAP: f64 = 14.0;
const ROW_H: f64 = 32.0;
const DETAIL_H: f64 = 14.0;
const KEY_ESCAPE: u16 = 53;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    General,
    Clipboard,
    Notices,
    Focus,
    About,
}

#[derive(Clone, Copy)]
enum Control {
    Switch(Flag),
    LoginItem,
    Choice(Number, &'static [isize]),
    Shortcut,
    Button(&'static str, fn()),
}

struct Row {
    title: &'static str,
    /// A second, fainter line. May be empty.
    detail: &'static str,
    control: Control,
}

struct Group {
    title: &'static str,
    rows: &'static [Row],
}

/// A group with the frame of its box, and its rows with theirs.
struct Placed {
    title: &'static str,
    frame: NSRect,
    rows: Vec<(&'static Row, NSRect)>,
}

const fn row(title: &'static str, detail: &'static str, control: Control) -> Row {
    Row {
        title,
        detail,
        control,
    }
}

const GENERAL: &[Group] = &[
    Group {
        title: "",
        rows: &[row("Launch at login", "", Control::LoginItem)],
    },
    Group {
        title: "Opening",
        rows: &[
            row(
                "Open when the pointer rests on the notch",
                "",
                Control::Switch(Flag::HoverOpen),
            ),
            row(
                "Wait before it opens",
                "",
                Control::Choice(Number::HoverDelay, &[100, 220, 400, 700]),
            ),
            row(
                "Keyboard shortcut",
                "Opens the clipboard, ready to search",
                Control::Shortcut,
            ),
        ],
    },
    Group {
        title: "Displays",
        rows: &[
            row(
                "Show on all displays",
                "",
                Control::Switch(Flag::AllDisplays),
            ),
            row(
                "Hide in full-screen apps",
                "The built-in display then shows only short labels",
                Control::Switch(Flag::HideInFullScreen),
            ),
        ],
    },
];

const CLIPBOARD: &[Group] = &[
    Group {
        title: "",
        rows: &[
            row(
                "Pause capture",
                "What you copy meanwhile is not recorded",
                Control::Switch(Flag::Paused),
            ),
            row(
                "Paste on click",
                "Needs the Accessibility permission. Without it a click only copies",
                Control::Switch(Flag::PasteOnClick),
            ),
        ],
    },
    Group {
        title: "History",
        rows: &[
            row(
                "Keep at most",
                "Pinned clips stay either way",
                Control::Choice(Number::MaxItems, &[100, 200, 500, 1000, 2000, 5000]),
            ),
            row(
                "Keep for",
                "",
                Control::Choice(Number::RetentionDays, &[7, 30, 90, 365, 3650]),
            ),
            row(
                "Delete everything that is not pinned",
                "",
                Control::Button("Clear\u{2026}", || status::clear_history(app().mtm)),
            ),
        ],
    },
];

const NOTICES: &[Group] = &[
    Group {
        title: "",
        rows: &[row(
            "Show details below the notch",
            "Agents, plan limits and the focus timer drop a card for a few seconds",
            Control::Switch(Flag::Cards),
        )],
    },
    Group {
        title: "Tell me about",
        rows: &[
            row("Agent sessions", "", Control::Switch(Flag::AgentActivity)),
            row("AI plan limits", "", Control::Switch(Flag::LimitActivity)),
            row("Focus timer", "", Control::Switch(Flag::FocusActivity)),
            row("New songs", "", Control::Switch(Flag::MusicActivity)),
            row("Copied clips", "", Control::Switch(Flag::CopyFeedback)),
            row("Battery and charging", "", Control::Switch(Flag::Battery)),
            row("Volume", "", Control::Switch(Flag::VolumeActivity)),
            row(
                "Headphones and sound output",
                "",
                Control::Switch(Flag::OutputActivity),
            ),
            row("Brightness", "", Control::Switch(Flag::BrightnessActivity)),
            row("Caps Lock", "", Control::Switch(Flag::CapsLock)),
        ],
    },
];

const FOCUS: &[Group] = &[
    Group {
        title: "Lengths",
        rows: &[
            row(
                "Focus session",
                "",
                Control::Choice(Number::FocusMinutes, &[15, 20, 25, 30, 45, 50, 60, 90]),
            ),
            row(
                "Short break",
                "",
                Control::Choice(Number::ShortBreakMinutes, &[3, 5, 10, 15]),
            ),
            row(
                "Long break",
                "",
                Control::Choice(Number::LongBreakMinutes, &[10, 15, 20, 30]),
            ),
            row(
                "Long break after",
                "",
                Control::Choice(Number::Round, &[2, 3, 4, 5, 6]),
            ),
        ],
    },
    Group {
        title: "",
        rows: &[row(
            "Play a sound when the time is up",
            "",
            Control::Switch(Flag::FocusSound),
        )],
    },
];

const ABOUT: &[Group] = &[Group {
    title: "",
    rows: &[
        row(
            "What is new",
            "Opens the list of changes in your browser",
            Control::Button("Open", || {
                if let Some(url) = NSURL::URLWithString(&ns(CHANGES)) {
                    NSWorkspace::sharedWorkspace().openURL(&url);
                }
            }),
        ),
        row(
            "Data folder",
            "History, shelf and tasks. They never leave this Mac",
            Control::Button("Show", || {
                let folder = NSURL::fileURLWithPath(&ns(&data_dir().to_string_lossy()));
                NSWorkspace::sharedWorkspace().openURL(&folder);
            }),
        ),
    ],
}];

impl Section {
    pub const ALL: [Section; 5] = [
        Section::General,
        Section::Clipboard,
        Section::Notices,
        Section::Focus,
        Section::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Clipboard => "Clipboard",
            Section::Notices => "Notices",
            Section::Focus => "Focus",
            Section::About => "About",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Section::General => "gearshape",
            Section::Clipboard => "doc.on.clipboard",
            Section::Notices => "bell",
            Section::Focus => "timer",
            Section::About => "info.circle",
        }
    }

    fn groups(self) -> &'static [Group] {
        match self {
            Section::General => GENERAL,
            Section::Clipboard => CLIPBOARD,
            Section::Notices => NOTICES,
            Section::Focus => FOCUS,
            Section::About => ABOUT,
        }
    }

    fn layout(self) -> Vec<Placed> {
        let mut y = if self == Section::About {
            ABOUT_TOP
        } else {
            TOP
        };
        let width = WIDTH - 2.0 * PAD;
        let mut out = Vec::new();
        for group in self.groups() {
            if !group.title.is_empty() {
                y += TITLE_H;
            }
            let top = y;
            let mut rows = Vec::new();
            for row in group.rows {
                let detail = if row.detail.is_empty() { 0.0 } else { DETAIL_H };
                rows.push((row, rect(PAD, y, width, ROW_H + detail)));
                y += ROW_H + detail;
            }
            out.push(Placed {
                title: group.title,
                frame: rect(PAD, top, width, y - top),
                rows,
            });
            y += GAP;
        }
        out
    }
}

/// How a number reads in its menu.
fn choice_text(number: Number, value: isize) -> String {
    match number {
        Number::MaxItems => format!("{value} clips"),
        Number::RetentionDays if value >= 365 => match value / 365 {
            1 => "1 year".to_string(),
            years => format!("{years} years"),
        },
        Number::RetentionDays if value == 1 => "1 day".to_string(),
        Number::RetentionDays => format!("{value} days"),
        Number::HoverDelay => match value {
            100 => "Short".to_string(),
            220 => "Normal".to_string(),
            400 => "Long".to_string(),
            700 => "Very long".to_string(),
            _ => format!("{value} ms"),
        },
        Number::Round => format!("{value} sessions"),
        _ => format!("{value} min"),
    }
}

/// The values to choose from. One that was set from the command line joins them.
fn choices(offered: &[isize], current: isize) -> Vec<isize> {
    let mut out = offered.to_vec();
    if let Err(place) = out.binary_search(&current) {
        out.insert(place, current);
    }
    out
}

fn is_on(flag: Flag) -> bool {
    // Pasting is off in effect until macOS allows it.
    let allowed = flag != Flag::PasteOnClick || is_sample() || clipboard::can_paste();
    settings::get(flag) && allowed
}

/// Changes a switch and everything that depends on it.
pub fn turn(flag: Flag, on: bool) {
    settings::set(flag, on);
    match flag {
        Flag::AllDisplays => app().rebuild_notches(),
        Flag::HideInFullScreen => app().check_full_screen(),
        Flag::PasteOnClick if on && !clipboard::can_paste() => {
            clipboard::request_paste_permission();
        }
        _ => {}
    }
    app().settings_changed();
}

fn choose(number: Number, value: isize) {
    settings::set_number(number, value);
    match number {
        // The history is trimmed later, so a slip of the hand can be taken back.
        Number::MaxItems | Number::RetentionDays | Number::HoverDelay => {}
        _ => app().focus.plan_changed(),
    }
}

enum Widget {
    Switch(Retained<NSSwitch>),
    Choice(Retained<NSPopUpButton>, RefCell<Vec<isize>>),
    Button(Retained<NSButton>),
}

impl Widget {
    fn control(&self) -> &NSControl {
        match self {
            Widget::Switch(view) => view,
            Widget::Choice(view, _) => view,
            Widget::Button(view) => view,
        }
    }
}

struct Line {
    control: Control,
    widget: Widget,
    frame: NSRect,
    _target: Retained<Target>,
}

impl Line {
    fn new(mtm: MainThreadMarker, row: &Row, frame: NSRect, page: &Canvas) -> Line {
        let widget = match row.control {
            Control::Switch(_) | Control::LoginItem => {
                let view = NSSwitch::new(mtm);
                view.setControlSize(NSControlSize::Small);
                Widget::Switch(view)
            }
            Control::Choice(..) => {
                Widget::Choice(NSPopUpButton::new(mtm), RefCell::new(Vec::new()))
            }
            Control::Shortcut | Control::Button(..) => {
                let view =
                    unsafe { NSButton::buttonWithTitle_target_action(&ns(""), None, None, mtm) };
                if let Control::Button(title, _) = row.control {
                    view.setTitle(&ns(title));
                }
                Widget::Button(view)
            }
        };
        let control = row.control;
        let target = match &widget {
            Widget::Switch(view) => {
                let view = view.clone();
                Target::new(mtm, move || {
                    let on = view.state() == NSControlStateValueOn;
                    match control {
                        Control::Switch(flag) => turn(flag, on),
                        _ => status::set_login_item(on),
                    }
                    app().settings_window.refresh();
                })
            }
            Widget::Choice(view, _) => {
                let view = view.clone();
                Target::new(mtm, move || {
                    if let Control::Choice(number, offered) = control {
                        let values = choices(offered, settings::number(number));
                        let index = view.indexOfSelectedItem().max(0) as usize;
                        if let Some(value) = values.get(index) {
                            choose(number, *value);
                        }
                    }
                })
            }
            Widget::Button(_) => Target::new(mtm, move || match control {
                Control::Button(_, press) => press(),
                _ => app().settings_window.record_shortcut(),
            }),
        };
        let view = widget.control();
        unsafe {
            view.setTarget(Some(&*target as &AnyObject));
            view.setAction(Some(sel!(fire:)));
        }
        view.setAccessibilityLabel(Some(&ns(row.title)));
        page.addSubview(view);
        Line {
            control,
            widget,
            frame,
            _target: target,
        }
    }

    /// Shows the current value and puts the control at the right end of its row.
    fn refresh(&self, recording: bool) {
        match (&self.widget, self.control) {
            (Widget::Switch(view), control) => {
                let on = match control {
                    Control::Switch(flag) => is_on(flag),
                    _ => status::login_item_enabled() == Some(true),
                };
                view.setState(if on {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
                if matches!(control, Control::LoginItem) {
                    // There is nothing to register outside an app bundle.
                    view.setEnabled(status::login_item_enabled().is_some());
                }
            }
            (Widget::Choice(view, shown), Control::Choice(number, offered)) => {
                let current = settings::number(number);
                let values = choices(offered, current);
                if *shown.borrow() != values {
                    view.removeAllItems();
                    for value in &values {
                        view.addItemWithTitle(&ns(&choice_text(number, *value)));
                    }
                    *shown.borrow_mut() = values.clone();
                }
                let index = values.iter().position(|v| *v == current).unwrap_or(0);
                view.selectItemAtIndex(index as isize);
            }
            (Widget::Button(view), Control::Shortcut) => {
                let title = if recording {
                    "Type a shortcut\u{2026}".to_string()
                } else {
                    hotkey::name(settings::hotkey())
                };
                view.setTitle(&ns(&title));
            }
            _ => {}
        }
        let view = self.widget.control();
        view.sizeToFit();
        let (size, r) = (view.frame().size, self.frame);
        view.setFrame(rect(
            r.origin.x + r.size.width - 12.0 - size.width,
            r.origin.y + (r.size.height - size.height) / 2.0,
            size.width,
            size.height,
        ));
    }
}

struct PageHandler(Section);

impl Handler for PageHandler {
    fn draw(&self, _view: &Canvas, _dirty: NSRect) {
        if self.0 == Section::About {
            if let Some(icon) = NSImage::imageNamed(&ns("NSApplicationIcon")) {
                draw_image(&icon, rect(PAD, 20.0, 72.0, 72.0), 1.0);
            }
            Text::new(20.0, Rgba::WHITE)
                .weight(Weight::Bold)
                .draw("LiteNotch", rect(PAD + 88.0, 32.0, 300.0, 26.0));
            Text::new(12.0, Rgba::white(0.55)).draw(
                concat!("Version ", env!("CARGO_PKG_VERSION")),
                rect(PAD + 88.0, 58.0, 300.0, 17.0),
            );
        }
        for Placed { title, frame, rows } in self.0.layout() {
            Text::new(11.5, Rgba::white(0.55))
                .weight(Weight::Semibold)
                .draw(
                    title,
                    rect(PAD + 2.0, frame.origin.y - TITLE_H + 2.0, 300.0, 16.0),
                );
            fill_rrect(frame, 9.0, Rgba::white(0.07));
            for (i, (row, r)) in rows.iter().enumerate() {
                if i > 0 {
                    let line = rect(PAD + 12.0, r.origin.y, r.size.width - 12.0, 1.0);
                    fill_rrect(line, 0.0, Rgba::white(0.07));
                }
                let x = PAD + 12.0;
                Text::new(13.0, Rgba::white(0.92))
                    .draw(row.title, rect(x, r.origin.y + 8.0, 400.0, 17.0));
                Text::new(11.0, Rgba::white(0.5))
                    .draw(row.detail, rect(x, r.origin.y + 25.0, 430.0, 15.0));
            }
        }
    }
}

struct Page {
    view: Retained<Canvas>,
    lines: Vec<Line>,
}

impl Page {
    fn new(mtm: MainThreadMarker, section: Section) -> Page {
        let view = Canvas::new(mtm, rect(0.0, 0.0, WIDTH, HEIGHT));
        view.set_handler(Rc::new(PageHandler(section)));
        let lines = section
            .layout()
            .into_iter()
            .flat_map(|group| group.rows)
            .map(|(row, frame)| Line::new(mtm, row, frame, &view))
            .collect();
        Page { view, lines }
    }
}

type Observer = Retained<ProtocolObject<dyn NSObjectProtocol>>;

/// What exists only while the window is open.
struct Open {
    window: Retained<NSWindow>,
    pages: Vec<Page>,
    observers: Vec<Observer>,
    /// Holds the target of its item.
    _menu: Menu,
}

#[derive(Default)]
pub struct SettingsWindow {
    open: RefCell<Option<Rc<Open>>>,
    /// Catches the keys while a new shortcut is typed.
    recorder: RefCell<Option<Retained<AnyObject>>>,
    closing: Cell<bool>,
}

impl SettingsWindow {
    pub fn show(&self) {
        let mtm = app().mtm;
        let open = self.open.borrow().clone();
        let open = open.unwrap_or_else(|| {
            let open = Rc::new(build(mtm));
            *self.open.borrow_mut() = Some(open.clone());
            open
        });
        self.refresh();
        // This app is otherwise never in front, and the window needs the keyboard.
        desk::come_to_front(mtm, Some(&open.window));
    }

    pub fn is_open(&self) -> bool {
        self.open.borrow().is_some() && !self.closing.get()
    }

    /// Shows the current settings if the window is open.
    pub fn refresh(&self) {
        let recording = self.recorder.borrow().is_some();
        let Some(open) = self.open.borrow().clone() else {
            return;
        };
        for line in open.pages.iter().flat_map(|page| &page.lines) {
            line.refresh(recording);
        }
    }

    /// Takes the next key press as the new shortcut. The Escape key keeps the old one.
    fn record_shortcut(&self) {
        if self.recorder.borrow().is_some() {
            self.stop_recording();
            return;
        }
        // The old shortcut would otherwise act instead of arriving here.
        app().hotkey.unregister();
        let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
            let event = unsafe { event.as_ref() };
            let modifiers = hotkey::modifiers(event.modifierFlags());
            let typed = (u32::from(event.keyCode()), modifiers);
            if event.keyCode() == KEY_ESCAPE && modifiers == 0 {
                app().settings_window.stop_recording();
            } else if hotkey::is_usable(typed) && app().hotkey.register(typed) {
                settings::set_hotkey(typed);
                app().settings_window.stop_recording();
            } else {
                NSBeep();
            }
            std::ptr::null_mut()
        });
        *self.recorder.borrow_mut() = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
        };
        self.refresh();
    }

    fn stop_recording(&self) {
        let Some(monitor) = self.recorder.borrow_mut().take() else {
            return;
        };
        unsafe { NSEvent::removeMonitor(&monitor) };
        if !settings::is_test() {
            app().hotkey.register(settings::hotkey());
        }
        self.refresh();
    }

    fn will_close(&self) {
        self.stop_recording();
        if self.closing.replace(true) {
            return;
        }
        NSApplication::sharedApplication(app().mtm).setMainMenu(None);
        app().presence.step_back();
        // The window is still at work here, so it goes a moment later.
        let _ = after(0.0, || {
            let window = &app().settings_window;
            let open = window.open.borrow_mut().take();
            if let Some(open) = open {
                let center = NSNotificationCenter::defaultCenter();
                for observer in &open.observers {
                    unsafe { center.removeObserver(observer.as_ref()) };
                }
            }
            window.closing.set(false);
        });
    }
}

fn build(mtm: MainThreadMarker) -> Open {
    let tabs = NSTabViewController::new(mtm);
    tabs.setTabStyle(NSTabViewControllerTabStyle::Toolbar);
    let mut pages = Vec::new();
    for section in Section::ALL {
        let page = Page::new(mtm, section);
        let controller = NSViewController::new(mtm);
        controller.setView(&page.view);
        controller.setTitle(Some(&ns(section.title())));
        controller.setPreferredContentSize(page.view.frame().size);
        let item = NSTabViewItem::tabViewItemWithViewController(&controller);
        item.setLabel(&ns(section.title()));
        item.setImage(
            NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &ns(section.icon()),
                Some(&ns(section.title())),
            )
            .as_deref(),
        );
        tabs.addTabViewItem(&item);
        pages.push(page);
    }
    let window = NSWindow::windowWithContentViewController(&tabs);
    window.setStyleMask(NSWindowStyleMask::Titled | NSWindowStyleMask::Closable);
    unsafe { window.setReleasedWhenClosed(false) };
    // The rows are drawn in light colours, like the notch.
    window.setAppearance(dark().as_deref());
    window.setContentSize(objc2_foundation::NSSize::new(WIDTH, HEIGHT));
    window.center();

    let center = NSNotificationCenter::defaultCenter();
    let observe = |name, f: fn()| {
        let block = RcBlock::new(move |_: NonNull<NSNotification>| f());
        let window: &AnyObject = &window;
        unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(name),
                Some(window),
                None,
                &block,
            )
        }
    };
    let observers = unsafe {
        vec![
            observe(NSWindowWillCloseNotification, || {
                app().settings_window.will_close();
            }),
            // A permission may have been given in the meantime.
            observe(NSWindowDidBecomeKeyNotification, || {
                app().settings_window.refresh();
            }),
            observe(NSWindowDidResignKeyNotification, || {
                app().settings_window.stop_recording();
            }),
        ]
    };
    Open {
        window,
        pages,
        observers,
        _menu: main_menu(mtm),
    }
}

fn dark() -> Option<Retained<NSAppearance>> {
    NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua })
}

/// Command-W works only through a main menu, which this app otherwise has no use for.
fn main_menu(mtm: MainThreadMarker) -> Menu {
    let mut window = Menu::new(mtm);
    window
        .item("Close", || {
            if let Some(open) = app().settings_window.open.borrow().clone() {
                open.window.performClose(None);
            }
        })
        .setKeyEquivalent(&ns("w"));
    let mut bar = Menu::new(mtm);
    bar.submenu("Window", window);
    NSApplication::sharedApplication(mtm).setMainMenu(Some(&bar.menu));
    bar
}

/// What "lite-notch check" does with the window. Rows go by their titles.
#[cfg(feature = "dev")]
impl SettingsWindow {
    fn line<T>(&self, title: &str, f: impl FnOnce(&Line) -> T) -> T {
        let open = self.open.borrow().clone().expect("an open window");
        let rows = Section::ALL.into_iter().zip(&open.pages);
        let mut lines = rows.flat_map(|(section, page)| {
            let rows = section.layout().into_iter().flat_map(|group| group.rows);
            rows.map(|(row, _)| row.title).zip(&page.lines)
        });
        let (_, line) = lines.find(|(name, _)| *name == title).expect("a row");
        f(line)
    }

    pub fn press(&self, title: &str) {
        self.line(title, |line| unsafe {
            line.widget.control().performClick(None);
        });
    }

    pub fn choose(&self, title: &str, item: &str) {
        self.line(title, |line| {
            if let Widget::Choice(view, _) = &line.widget {
                view.selectItemWithTitle(&ns(item));
                unsafe { view.sendAction_to(view.action(), view.target().as_deref()) };
            }
        });
    }

    pub fn title(&self, title: &str) -> String {
        self.line(title, |line| match &line.widget {
            Widget::Button(view) => view.title().to_string(),
            Widget::Choice(view, _) => view
                .titleOfSelectedItem()
                .map_or(String::new(), |title| title.to_string()),
            Widget::Switch(_) => String::new(),
        })
    }

    pub fn close(&self) {
        let open = self.open.borrow().clone().expect("an open window");
        open.window.performClose(None);
    }
}

/// Pictures of every page, for "lite-notch render".
#[cfg(feature = "dev")]
pub fn render(mtm: MainThreadMarker, write: impl Fn(&str, &Canvas)) {
    for section in Section::ALL {
        let page = Page::new(mtm, section);
        // Without a window the controls would be drawn in light colours, and coarsely.
        let controller = NSViewController::new(mtm);
        controller.setView(&page.view);
        let window = NSWindow::windowWithContentViewController(&controller);
        window.setAppearance(dark().as_deref());
        page.lines.iter().for_each(|line| line.refresh(false));
        write(&section.title().to_lowercase(), &page.view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_fits_the_window() {
        for section in Section::ALL {
            let last = section.layout().pop().unwrap().frame;
            let bottom = last.origin.y + last.size.height;
            assert!(bottom + 10.0 <= HEIGHT, "{section:?} ends at {bottom}");
        }
    }

    #[test]
    fn offers_a_value_from_the_command_line() {
        assert_eq!(choices(&[15, 25, 50], 25), [15, 25, 50]);
        assert_eq!(choices(&[15, 25, 50], 40), [15, 25, 40, 50]);
        assert_eq!(choices(&[15, 25, 50], 5), [5, 15, 25, 50]);
    }

    #[test]
    fn every_switch_is_in_the_window_once() {
        let mut seen = Vec::new();
        for group in Section::ALL.into_iter().flat_map(Section::groups) {
            for row in group.rows {
                if let Control::Switch(flag) = row.control {
                    assert!(!seen.contains(&flag), "{flag:?}");
                    seen.push(flag);
                }
            }
        }
        assert_eq!(seen.len(), Flag::ALL.len());
    }

    #[test]
    fn names_choices() {
        assert_eq!(choice_text(Number::RetentionDays, 30), "30 days");
        assert_eq!(choice_text(Number::RetentionDays, 365), "1 year");
        assert_eq!(choice_text(Number::RetentionDays, 3650), "10 years");
        assert_eq!(choice_text(Number::HoverDelay, 220), "Normal");
        assert_eq!(choice_text(Number::HoverDelay, 150), "150 ms");
        assert_eq!(choice_text(Number::Round, 4), "4 sessions");
    }
}
