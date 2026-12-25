//! Menus built from closures.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{NSControlStateValueOn, NSEvent, NSMenu, NSMenuItem, NSView};
use objc2_foundation::NSPoint;

use crate::objc::{Target, ns};

/// A menu that owns the targets of its items. Keep it alive while the menu can be shown.
pub struct Menu {
    mtm: MainThreadMarker,
    pub menu: Retained<NSMenu>,
    targets: Vec<Retained<Target>>,
    submenus: Vec<Menu>,
}

impl Menu {
    pub fn new(mtm: MainThreadMarker) -> Menu {
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        Menu {
            mtm,
            menu,
            targets: Vec::new(),
            submenus: Vec::new(),
        }
    }

    pub fn item(&mut self, title: &str, action: impl Fn() + 'static) -> Retained<NSMenuItem> {
        let target = Target::new(self.mtm, action);
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(self.mtm),
                &ns(title),
                Some(sel!(fire:)),
                &ns(""),
            )
        };
        unsafe { item.setTarget(Some(&*target as &AnyObject)) };
        self.menu.addItem(&item);
        self.targets.push(target);
        item
    }

    /// An item with a checkmark showing the current value of a setting.
    pub fn toggle(&mut self, title: &str, on: bool, action: impl Fn() + 'static) {
        let item = self.item(title, action);
        if on {
            item.setState(NSControlStateValueOn);
        }
    }

    /// A greyed-out line of text.
    pub fn note(&mut self, title: &str) {
        let item = self.item(title, || {});
        item.setEnabled(false);
    }

    pub fn separator(&mut self) {
        self.menu.addItem(&NSMenuItem::separatorItem(self.mtm));
    }

    pub fn submenu(&mut self, title: &str, sub: Menu) {
        let item = self.item(title, || {});
        item.setSubmenu(Some(&sub.menu));
        self.submenus.push(sub);
    }

    /// Shows the menu as a context menu and waits until it closes.
    pub fn popup(&self, event: &NSEvent, view: &NSView) {
        NSMenu::popUpContextMenu_withEvent_forView(&self.menu, event, view);
    }

    /// Shows the menu at a point in the view and waits until it closes.
    pub fn popup_at(&self, point: NSPoint, view: &NSView) {
        self.menu
            .popUpMenuPositioningItem_atLocation_inView(None, point, Some(view));
    }
}
