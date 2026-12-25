mod activity;
mod agents;
mod app;
mod classify;
mod clip_page;
mod clipboard;
mod draw;
mod hotkey;
mod images;
mod media;
mod menu;
mod notch;
mod objc;
mod power;
mod settings;
mod status;
mod store;

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{NSDistributedNotificationCenter, NSNotification, NSString};

const CONTROL_NOTIFICATION: &str = "local.minhman.litenotch.control";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("ctl") => send_control(&args[2..].join(" ")),
        _ => run(),
    }
}

fn run() {
    let mtm = MainThreadMarker::new().expect("must start on the main thread");
    let application = NSApplication::sharedApplication(mtm);
    application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    if let Err(message) = app::init(mtm) {
        eprintln!("lite-notch: {message}");
        std::process::exit(1);
    }
    listen_for_control();
    application.run();
}

/// Sends a command to the running app, for example "lite-notch ctl toggle".
fn send_control(command: &str) {
    let center = NSDistributedNotificationCenter::defaultCenter();
    unsafe {
        center.postNotificationName_object_userInfo_deliverImmediately(
            &NSString::from_str(CONTROL_NOTIFICATION),
            Some(&NSString::from_str(command)),
            None,
            true,
        );
    }
}

fn listen_for_control() {
    let block = RcBlock::new(|note: NonNull<NSNotification>| {
        let command = unsafe { note.as_ref() }
            .object()
            .and_then(|o| o.downcast::<NSString>().ok())
            .map(|s| s.to_string())
            .unwrap_or_default();
        app::app().control(&command);
    });
    let center = NSDistributedNotificationCenter::defaultCenter();
    let observer = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(&NSString::from_str(CONTROL_NOTIFICATION)),
            None,
            None,
            &block,
        )
    };
    // The observation lasts for the life of the process.
    std::mem::forget(observer);
}
