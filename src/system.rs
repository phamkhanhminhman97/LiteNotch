//! How busy the Mac is. The readings begin when the page opens and end when it closes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::NSEvent;
use objc2_foundation::{NSPoint, NSRect, NSTimer};

use crate::activity::{GREEN, ORANGE, RED};
use crate::app::app;
use crate::classify::fmt_bytes;
use crate::draw::{
    Rgba, Text, Weight, contains, draw_image, draw_symbol, fill_rrect, rect, stroke_arc,
};
use crate::notch::{BODY_H, Notch, OPEN_W, Page};
use crate::objc::{Canvas, Handler, after};
use crate::stats::{AppUse, Pressure, Reading, Sampler};

/// The first reading has nothing to compare with, so the second one follows soon.
const FIRST_SECONDS: f64 = 0.7;
const TICK_SECONDS: f64 = 2.0;

#[derive(Default)]
pub struct System {
    visible: Cell<bool>,
    /// A reading is under way on another thread, which has the sampler.
    busy: Cell<bool>,
    sampler: RefCell<Option<Sampler>>,
    pub(crate) reading: RefCell<Option<Reading>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    /// Lists the apps by memory. Otherwise by processor time.
    by_memory: Cell<bool>,
}

impl System {
    /// Reads only while a page that shows it is on screen.
    pub fn set_visible(&self, visible: bool) {
        if visible == self.visible.replace(visible) {
            return;
        }
        if visible {
            self.look(Sampler::new());
        } else {
            self.sampler.take();
            self.reading.take();
            if let Some(timer) = self.timer.take() {
                timer.invalidate();
            }
        }
    }

    /// Reads on another thread, because the first look at every program takes a while.
    fn look(&self, mut sampler: Sampler) {
        if self.busy.replace(true) {
            return;
        }
        std::thread::spawn(move || {
            let reading = autoreleasepool(|_| sampler.read());
            DispatchQueue::main().exec_async(move || app().system.looked(sampler, reading));
        });
    }

    fn looked(&self, sampler: Sampler, reading: Reading) {
        self.busy.set(false);
        if !self.visible.get() {
            return;
        }
        let wait = if reading.cpu.is_none() {
            FIRST_SECONDS
        } else {
            TICK_SECONDS
        };
        self.reading.replace(Some(reading));
        self.sampler.replace(Some(sampler));
        let timer = after(wait, || {
            let system = &app().system;
            if let Some(sampler) = system.sampler.take() {
                system.look(sampler);
            }
        });
        if let Some(old) = self.timer.replace(Some(timer)) {
            old.invalidate();
        }
        app().page_changed(Page::System);
    }
}

const LIST_X: f64 = 418.0;
const LIST_W: f64 = OPEN_W - LIST_X - 16.0;
const LIST_Y: f64 = 28.0;
const ROW_H: f64 = 24.0;
const ROWS: usize = 5;
const COLUMN_W: f64 = 58.0;
const CPU_COLUMN: NSRect = column(1.0);
const MEMORY_COLUMN: NSRect = column(0.0);
const GAUGE_W: f64 = 96.0;
const GAUGE_RADIUS: f64 = 24.0;

/// Heading of a column, counted from the right edge. A click sorts by it.
const fn column(from_right: f64) -> NSRect {
    NSRect::new(
        NSPoint::new(LIST_X + LIST_W - (from_right + 1.0) * COLUMN_W, 4.0),
        objc2_foundation::NSSize::new(COLUMN_W, 20.0),
    )
}

/// The apps that use the most, at most as many as the list has rows.
fn top(apps: &[AppUse], by_memory: bool) -> Vec<&AppUse> {
    let mut apps: Vec<&AppUse> = apps.iter().collect();
    apps.sort_by(|a, b| {
        let (cpu, memory) = (b.cpu.total_cmp(&a.cpu), b.memory.cmp(&a.memory));
        if by_memory {
            memory.then(cpu)
        } else {
            cpu.then(memory)
        }
    });
    apps.truncate(ROWS);
    apps
}

/// Memory counts in powers of two, unlike disks. A Mac with 32 GB has 32 of these.
fn memory_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb < 1000.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{:.1} GB", mb / 1024.0)
    }
}

fn share_text(share: f64) -> String {
    let percent = share * 100.0;
    if percent < 9.95 {
        format!("{percent:.1}%")
    } else {
        format!("{percent:.0}%")
    }
}

fn uptime_text(seconds: f64) -> String {
    let minutes = seconds.max(0.0) as u64 / 60;
    let (days, hours) = (minutes / 1440, minutes / 60 % 24);
    match (days, hours) {
        (0, 0) => format!("Up {minutes} min"),
        (0, _) => format!("Up {hours} h {} min", minutes % 60),
        _ => format!("Up {days} d {hours} h"),
    }
}

fn load_color(share: f64) -> Rgba {
    match share {
        ..0.75 => GREEN,
        ..0.9 => ORANGE,
        _ => RED,
    }
}

pub struct SystemPage {
    pub view: Retained<Canvas>,
}

struct SystemHandler;

impl Handler for SystemHandler {
    fn draw(&self, _view: &Canvas, _dirty: NSRect) {
        let system = &app().system;
        let reading = system.reading.borrow();
        let Some(reading) = reading.as_ref() else {
            return;
        };
        draw_gauges(reading);
        draw_line(reading);
        fill_rrect(
            rect(LIST_X - 16.0, 12.0, 1.0, BODY_H - 28.0),
            0.0,
            Rgba::white(0.1),
        );
        draw_apps(&reading.apps, system.by_memory.get());
    }

    fn mouse_up(&self, _view: &Canvas, p: NSPoint, _ev: &NSEvent) {
        for (column, by_memory) in [(CPU_COLUMN, false), (MEMORY_COLUMN, true)] {
            if contains(column, p) {
                app().system.by_memory.set(by_memory);
                app().page_changed(Page::System);
            }
        }
    }
}

fn draw_gauges(reading: &Reading) {
    let part = |used: u64, total: u64| used as f64 / total.max(1) as f64;
    let memory = part(reading.memory_used, reading.memory_total);
    let disk = 1.0 - part(reading.disk_free, reading.disk_total);
    // macOS fills the memory on purpose, so only its own word tells when there is too little.
    let memory_color = match reading.pressure {
        Pressure::Normal => GREEN,
        Pressure::Warning => ORANGE,
        Pressure::Critical => RED,
    };
    let color = |share: Option<f64>| load_color(share.unwrap_or(0.0));
    let gauges = [
        (
            "CPU",
            reading.cpu,
            color(reading.cpu),
            format!("{} cores", reading.cores),
        ),
        ("GPU", reading.gpu, color(reading.gpu), String::new()),
        (
            "Memory",
            Some(memory),
            memory_color,
            format!(
                "{:.1} of {}",
                reading.memory_used as f64 / 1_073_741_824.0,
                memory_text(reading.memory_total).replace(".0", "")
            ),
        ),
        (
            "Disk",
            Some(disk),
            load_color(disk),
            format!("{} free", fmt_bytes(reading.disk_free)),
        ),
    ];
    for (i, (name, share, color, detail)) in gauges.into_iter().enumerate() {
        let x = 8.0 + i as f64 * GAUGE_W;
        let center = NSPoint::new(x + GAUGE_W / 2.0, 36.0);
        stroke_arc(center, GAUGE_RADIUS, 5.0, 1.0, Rgba::white(0.1));
        if let Some(share) = share {
            stroke_arc(center, GAUGE_RADIUS, 5.0, share, color);
        }
        Text::new(12.0, Rgba::WHITE)
            .weight(Weight::Semibold)
            .tabular()
            .center()
            .draw(
                &share.map_or("\u{2013}".to_string(), |s| format!("{:.0}%", s * 100.0)),
                rect(x, center.y - 8.0, GAUGE_W, 16.0),
            );
        Text::new(11.5, Rgba::white(0.9))
            .weight(Weight::Semibold)
            .center()
            .draw(name, rect(x, 68.0, GAUGE_W, 15.0));
        Text::new(10.5, Rgba::white(0.45))
            .tabular()
            .center()
            .draw(&detail, rect(x, 84.0, GAUGE_W, 14.0));
    }
}

/// Network and uptime, under the gauges.
fn draw_line(reading: &Reading) {
    let speed = |bytes: Option<f64>| {
        bytes.map_or("\u{2013}".to_string(), |b| {
            format!("{}/s", fmt_bytes(b as u64))
        })
    };
    let y = 118.0;
    let text = Text::new(11.5, Rgba::white(0.75)).tabular();
    for (icon, bytes, x) in [
        ("arrow.down", reading.network.map(|n| n.0), 22.0),
        ("arrow.up", reading.network.map(|n| n.1), 136.0),
    ] {
        draw_symbol(icon, 10.0, Rgba::white(0.45), rect(x, y, 14.0, 16.0));
        text.draw(&speed(bytes), rect(x + 18.0, y, 92.0, 16.0));
    }
    Text::new(11.5, Rgba::white(0.45)).tabular().right().draw(
        &uptime_text(reading.uptime),
        rect(250.0, y, LIST_X - 16.0 - 250.0 - 14.0, 16.0),
    );
}

fn draw_apps(apps: &[AppUse], by_memory: bool) {
    let heading = |name: &str, r: NSRect, sorted: bool| {
        Text::new(10.5, Rgba::white(if sorted { 0.9 } else { 0.45 }))
            .weight(Weight::Semibold)
            .right()
            .draw(name, rect(r.origin.x, r.origin.y + 4.0, r.size.width, 14.0));
    };
    heading("CPU", CPU_COLUMN, !by_memory);
    heading("Memory", MEMORY_COLUMN, by_memory);
    let title = rect(LIST_X, 8.0, 120.0, 14.0);
    if apps.is_empty() {
        Text::new(10.5, Rgba::white(0.45)).draw("Measuring\u{2026}", title);
        return;
    }
    Text::new(10.5, Rgba::white(0.45)).draw("Your apps", title);
    let number = Text::new(11.5, Rgba::white(0.75)).tabular().right();
    for (i, app_use) in top(apps, by_memory).into_iter().enumerate() {
        let y = LIST_Y + i as f64 * ROW_H;
        let icon = rect(LIST_X, y + 2.0, 16.0, 16.0);
        match &app_use.bundle {
            Some(path) => draw_image(&app().cache.file_icon(path), icon, 1.0),
            None => draw_symbol("terminal", 11.0, Rgba::white(0.5), icon),
        }
        let name_w = CPU_COLUMN.origin.x - LIST_X - 24.0;
        Text::new(12.0, Rgba::white(0.92))
            .draw(&app_use.name, rect(LIST_X + 24.0, y + 2.0, name_w, 16.0));
        for (column, value) in [
            (CPU_COLUMN, share_text(app_use.cpu)),
            (MEMORY_COLUMN, memory_text(app_use.memory)),
        ] {
            number.draw(&value, rect(column.origin.x, y + 3.0, COLUMN_W, 16.0));
        }
    }
}

impl SystemPage {
    pub fn new(mtm: MainThreadMarker, notch: &Notch) -> SystemPage {
        let view = Canvas::new(mtm, rect(0.0, notch.geom.strip_h(), OPEN_W, BODY_H));
        view.set_handler(Rc::new(SystemHandler));
        view.setHidden(true);
        SystemPage { view }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_the_apps_that_use_the_most() {
        let app = |name: &str, cpu: f64, memory: u64| AppUse {
            name: name.into(),
            bundle: None,
            cpu,
            memory,
        };
        let apps = [
            app("idle", 0.0, 10),
            app("busy", 0.4, 20),
            app("big", 0.0, 900),
            app("a", 0.01, 1),
            app("b", 0.02, 2),
            app("c", 0.03, 3),
        ];
        let names = |by_memory: bool| -> Vec<String> {
            let top = top(&apps, by_memory);
            top.iter().map(|app| app.name.to_string()).collect()
        };
        assert_eq!(names(false), ["busy", "c", "b", "a", "big"]);
        assert_eq!(names(true), ["big", "busy", "idle", "c", "b"]);
    }

    #[test]
    fn writes_numbers() {
        assert_eq!(memory_text(34_359_738_368), "32.0 GB");
        assert_eq!(memory_text(564_133_888), "538 MB");
        assert_eq!(
            (share_text(0.0571), share_text(0.607)),
            ("5.7%".into(), "61%".into())
        );
        assert_eq!(uptime_text(300.0), "Up 5 min");
        assert_eq!(uptime_text(36_900.0), "Up 10 h 15 min");
        assert_eq!(uptime_text(273_600.0), "Up 3 d 4 h");
    }
}
