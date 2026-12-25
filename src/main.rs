mod activity;
mod agents;
mod app;
mod classify;
mod clip_page;
mod clipboard;
mod draw;
mod focus;
mod hotkey;
mod images;
mod media;
mod menu;
mod notch;
mod objc;
mod power;
mod presence;
mod settings;
mod shelf;
mod status;
mod store;

use std::io::Write;

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{NSDistributedNotificationCenter, NSString};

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
    log_panics();
    // Two copies of the app would record every copy twice. The lock lasts until the process ends.
    let _ = std::fs::create_dir_all(app::data_dir());
    let lock = std::fs::File::create(app::data_dir().join("lock"));
    if lock.as_ref().is_ok_and(|file| file.try_lock().is_err()) {
        eprintln!("lite-notch: already running");
        std::process::exit(1);
    }
    let application = NSApplication::sharedApplication(mtm);
    application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    if let Err(message) = app::init(mtm) {
        eprintln!("lite-notch: {message}");
        std::process::exit(1);
    }
    objc::on_distributed(mtm, CONTROL_NOTIFICATION, |note| {
        let command = note
            .object()
            .and_then(|o| o.downcast::<NSString>().ok())
            .map(|s| s.to_string())
            .unwrap_or_default();
        app::app().control(&command);
    });
    application.run();
}

/// Writes the reason of a crash to ~/Library/Logs/LiteNotch.log, because the standard error of an
/// app that Finder opened goes nowhere.
fn log_panics() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        usual(info);
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(home.join("Library/Logs/LiteNotch.log"));
        if let Ok(mut log) = log {
            let _ = writeln!(log, "{:.0} {info}", app::now());
        }
    }));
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
