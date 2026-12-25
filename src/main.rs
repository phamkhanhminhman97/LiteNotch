mod activity;
mod agents;
mod app;
mod brightness;
mod card;
#[cfg(feature = "dev")]
mod check;
mod classify;
mod clip_page;
mod clipboard;
mod desk;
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
#[cfg(feature = "dev")]
mod sample;
mod settings;
mod settings_window;
mod shelf;
mod sound;
mod stats;
mod status;
mod store;
mod system;

use std::io::Write;

use objc2::MainThreadMarker;
use objc2_app_kit::{NSAlert, NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{NSDistributedNotificationCenter, NSString};

/// Name of the notification that carries a command. A test instance has its own, so that it does
/// not follow what is meant for the real app, or the other way around.
fn control_notification() -> String {
    let test = settings::test_domain().unwrap_or_default();
    format!("local.minhman.litenotch.control{test}")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("ctl") => send_control(&args[2..].join(" ")),
        #[cfg(feature = "dev")]
        Some("render") => sample::render(args.get(2).map_or("screens", String::as_str)),
        #[cfg(feature = "dev")]
        Some("check") => check::run(),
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
        log(&message);
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&NSString::from_str("LiteNotch could not start"));
        alert.setInformativeText(&NSString::from_str(&message));
        #[allow(deprecated)]
        application.activateIgnoringOtherApps(true);
        alert.runModal();
        std::process::exit(1);
    }
    objc::on_distributed(mtm, &control_notification(), |note| {
        let command = note
            .object()
            .and_then(|o| o.downcast::<NSString>().ok())
            .map(|s| s.to_string())
            .unwrap_or_default();
        app::app().control(&command);
    });
    application.run();
}

/// Adds a line to ~/Library/Logs/LiteNotch.log, because the standard error of an app that Finder
/// opened goes nowhere.
fn log(line: &str) {
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join("Library/Logs/LiteNotch.log"));
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{:.0} {line}", app::now());
    }
}

/// Writes the reason of a crash in this code to the log. macOS keeps its own report of any other.
fn log_panics() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        usual(info);
        log(&info.to_string());
    }));
}

/// Sends a command to the running app, for example "lite-notch ctl toggle".
fn send_control(command: &str) {
    let center = NSDistributedNotificationCenter::defaultCenter();
    unsafe {
        center.postNotificationName_object_userInfo_deliverImmediately(
            &NSString::from_str(&control_notification()),
            Some(&NSString::from_str(command)),
            None,
            true,
        );
    }
}
