//! The menu bar item and its menu, which the open panel also shows, and the login item.

use std::cell::RefCell;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSApplicationActivationOptions,
    NSCompositingOperation, NSGraphicsContext, NSImage, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength, NSWorkspace,
};
use objc2_foundation::{NSBundle, NSError, NSRect, NSSize};

use crate::app::app;
use crate::draw::{Rgba, fill_rrect, rect};
use crate::hotkey;
use crate::menu::Menu;
use crate::objc::{Target, ns};
use crate::settings::{self, Flag};
use crate::settings_window;

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

pub struct StatusItem {
    item: Retained<NSStatusItem>,
    _target: Retained<Target>,
    menu: RefCell<Option<Menu>>,
}

impl StatusItem {
    pub fn new(mtm: MainThreadMarker) -> StatusItem {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let target = Target::new(mtm, || {
            if let Some(status) = &app().status {
                status.show_menu();
            }
        });
        if let Some(button) = item.button(mtm) {
            button.setImage(Some(&menu_bar_icon()));
            unsafe {
                button.setTarget(Some(&*target as &AnyObject));
                button.setAction(Some(sel!(fire:)));
            }
        }
        StatusItem {
            item,
            _target: target,
            menu: RefCell::new(None),
        }
    }

    // The menu is rebuilt on every click so its checkmarks match the current settings.
    fn show_menu(&self) {
        let mtm = app().mtm;
        let menu = build_menu(mtm);
        self.item.setMenu(Some(&menu.menu));
        *self.menu.borrow_mut() = Some(menu);
        if let Some(button) = self.item.button(mtm) {
            unsafe { button.performClick(None) };
        }
        self.item.setMenu(None);
    }
}

/// The clipboard of the app icon as a one-colour template, which macOS tints for the menu bar.
fn menu_bar_icon() -> Retained<NSImage> {
    let handler = RcBlock::new(|_: NSRect| {
        let Some(context) = NSGraphicsContext::currentContext() else {
            return Bool::NO;
        };
        fill_rrect(rect(2.0, 2.0, 14.0, 15.0), 3.5, Rgba::BLACK);
        // The gap around the clip and the two lines of text are cut out of the board.
        context.setCompositingOperation(NSCompositingOperation::Clear);
        fill_rrect(rect(4.0, -3.0, 10.0, 10.0), 3.5, Rgba::BLACK);
        fill_rrect(rect(5.0, 9.0, 8.0, 1.5), 0.75, Rgba::BLACK);
        fill_rrect(rect(5.0, 12.5, 5.0, 1.5), 0.75, Rgba::BLACK);
        context.setCompositingOperation(NSCompositingOperation::SourceOver);
        fill_rrect(rect(5.5, 0.5, 7.0, 5.0), 2.0, Rgba::BLACK);
        Bool::YES
    });
    let image =
        NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(18.0, 18.0), true, &handler);
    image.setTemplate(true);
    image
}

pub fn build_menu(mtm: MainThreadMarker) -> Menu {
    let mut menu = Menu::new(mtm);
    let open = if app().hotkey.is_registered() {
        let shortcut = hotkey::name(settings::hotkey());
        format!("Open Clipboard          {shortcut}")
    } else {
        "Open Clipboard".to_string()
    };
    menu.item(&open, || app().hotkey_pressed());
    let paused = settings::get(Flag::Paused);
    menu.toggle("Pause Clipboard Capture", paused, move || {
        settings_window::turn(Flag::Paused, !paused);
    });
    menu.item("Clear History\u{2026}", || clear_history(app().mtm));
    menu.separator();
    menu.item("Settings\u{2026}", || app().settings_window.show());
    menu.separator();
    menu.item("Quit LiteNotch", || {
        NSApplication::sharedApplication(app().mtm).terminate(None)
    });
    menu
}

pub fn clear_history(mtm: MainThreadMarker) {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns("Clear clipboard history?"));
    alert.setInformativeText(&ns(
        "Every item that is not pinned will be deleted. This cannot be undone.",
    ));
    alert.addButtonWithTitle(&ns("Clear"));
    alert.addButtonWithTitle(&ns("Cancel"));
    let before = NSWorkspace::sharedWorkspace().frontmostApplication();
    #[allow(deprecated)]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    let answer = alert.runModal();
    // This app is otherwise never in front, so the keyboard goes back to where it was.
    if let Some(before) = before {
        before.activateWithOptions(NSApplicationActivationOptions::empty());
    }
    if answer == NSAlertFirstButtonReturn {
        let store = &app().store;
        store.clear_unpinned();
        store.sweep_files(crate::app::now());
        app().cache.drop_thumbs();
        app().settings_changed();
    }
}

fn login_service() -> Option<Retained<AnyObject>> {
    NSBundle::mainBundle().bundleIdentifier()?;
    let class = AnyClass::get(c"SMAppService")?;
    unsafe { msg_send![class, mainAppService] }
}

/// None when the binary runs outside an app bundle, where a login item cannot be registered.
pub fn login_item_enabled() -> Option<bool> {
    let service = login_service()?;
    Some(login_status(&service) == LOGIN_ENABLED)
}

/// Values of SMAppServiceStatus.
const LOGIN_ENABLED: isize = 1;
const LOGIN_NEEDS_APPROVAL: isize = 2;

fn login_status(service: &AnyObject) -> isize {
    unsafe { msg_send![service, status] }
}

pub fn set_login_item(enabled: bool) {
    let Some(service) = login_service() else {
        return;
    };
    let mut error: *mut NSError = std::ptr::null_mut();
    let done: bool = unsafe {
        if enabled {
            msg_send![&*service, registerAndReturnError: &mut error]
        } else {
            msg_send![&*service, unregisterAndReturnError: &mut error]
        }
    };
    // Someone who once switched the item off in System Settings has to allow it there again.
    if enabled
        && login_status(&service) == LOGIN_NEEDS_APPROVAL
        && let Some(class) = AnyClass::get(c"SMAppService")
    {
        let _: () = unsafe { msg_send![class, openSystemSettingsLoginItems] };
    } else if !done {
        let reason = unsafe { error.as_ref() }.map(|e| e.localizedDescription());
        let alert = NSAlert::new(app().mtm);
        alert.setMessageText(&ns("The login item could not be changed"));
        alert.setInformativeText(&reason.unwrap_or_default());
        alert.runModal();
    }
}
