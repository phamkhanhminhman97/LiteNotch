//! "lite-notch render <folder>" draws every page, notice and settings page with made-up data into
//! PNG files. Nothing appears on screen, and the real history and settings are left alone. The
//! same code gives the same pictures, so two folders show what a change did.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, UNIX_EPOCH};

use agent_sessions::{AgentKind, Limits, Notice, Session, Status};
use now_playing::NowPlaying;
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSImage};
use objc2_foundation::{NSData, NSDate, NSPoint, NSRect, NSRunLoop};

use crate::activity::{Activity, GREEN, RED};
use crate::agents;
use crate::app::{self, App};
use crate::classify::{Kind, content_hash};
use crate::draw::{Rgba, Text, Weight, fill_circle, fill_gradient, fill_rrect, rect};
use crate::focus::{self, Phase, Run};
use crate::images;
use crate::notch::{Button, Geom, Page};
use crate::objc::{Canvas, Handler};
use crate::settings_window;
use crate::stats::{AppUse, Pressure, Reading};
use crate::store::NewItem;

/// Friday, 25 December 2026, 16:42 in Hanoi.
const NOW: f64 = 1_798_191_720.0;
const MINUTE: f64 = 60.0;
const HOUR: f64 = 3600.0;
const GB: f64 = 1_073_741_824.0;
/// The display of a 16-inch MacBook Pro.
pub const GEOM: Geom = Geom {
    screen: NSRect::new(
        NSPoint::new(0.0, 0.0),
        objc2_foundation::NSSize::new(1728.0, 1117.0),
    ),
    notch_w: 185.0,
    notch_h: 38.0,
    has_notch: true,
};

/// Points this process at an empty folder, away from the real history, settings and agent sessions.
/// Must run before anything else.
pub fn sandbox(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("lite-notch-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&home).expect("a folder for the made-up data");
    // SAFETY: no other thread runs yet.
    unsafe {
        std::env::set_var("LITENOTCH_DIR", &home);
        std::env::set_var("HOME", &home);
        std::env::set_var("TZ", "Asia/Ho_Chi_Minh");
    }
    home
}

pub fn render(folder: &str) {
    let mtm = MainThreadMarker::new().expect("must start on the main thread");
    let out = std::path::absolute(folder).expect("a folder to write to");
    std::fs::create_dir_all(&out).expect("a folder to write to");
    let home = sandbox("render");
    app::use_sample_time(NOW);
    NSApplication::sharedApplication(mtm)
        .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let app = app::create(mtm).expect("a new store");
    fill(&app, mtm, &home);

    let file = |name: &str| {
        out.join(format!("{name}.png"))
            .to_string_lossy()
            .into_owned()
    };
    let notch = app.add_notch(GEOM);
    let first = file("shelf");
    notch.set_page(Page::Shelf);
    // The first look asks Quick Look for the pictures, which come a moment later.
    notch.snapshot(&first);
    NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(2.0));
    for page in Page::ALL {
        notch.set_page(page);
        notch.snapshot(&file(page.key()));
    }
    notch.show_name(Button::Pin);
    notch.snapshot(&file("button-name"));

    for (name, activity) in notices(&app) {
        app.activities.alert(activity, HOUR);
        notch.snapshot_closed(&file(&format!("notice-{name}")));
    }
    settings_window::render(mtm, |name, view| {
        let background = Rgba(0.12, 0.12, 0.13, 1.0);
        images::view_png(&file(&format!("settings-{name}")), view, background);
    });
    let _ = std::fs::remove_dir_all(&home);
    println!("wrote {}", out.display());
}

fn fill(app: &Rc<App>, mtm: MainThreadMarker, home: &Path) {
    let clip = |kind: Kind, ago: f64, app_id: &str, text: &str| {
        let item = NewItem {
            kind,
            ts: NOW - ago,
            app_id,
            app_name: "",
            text,
            search: "",
            hash: content_hash(kind as u8, text.as_bytes()),
            bytes: text.len() as i64,
            rtf: None,
            html: None,
        };
        app.store.insert(&item).expect("a clip in the store").0
    };
    let files = sample_files(mtm, home);
    let report = files[0].to_string_lossy();
    clip(Kind::Files, 26.0 * HOUR, "com.apple.finder", &report);
    let shopping = "Mua sữa, bánh mì và cà phê";
    clip(Kind::Text, 2.0 * HOUR, "com.apple.Notes", shopping);
    clip(Kind::Color, 25.0 * MINUTE, "com.apple.Safari", "#FF8A1F");
    let link = "https://rust-lang.org/learn";
    clip(Kind::Link, 10.0 * MINUTE, "com.apple.Safari", link);
    let command = "cargo test --workspace";
    let pinned = clip(Kind::Text, MINUTE, "com.apple.Terminal", command);
    app.store.set_pinned(pinned, true);

    for (i, path) in files.iter().rev().enumerate() {
        app.store
            .shelf_add(&path.to_string_lossy(), None, NOW - HOUR + i as f64);
    }
    for (i, task) in [
        "Đọc chương 4",
        "Trả lời email của khách",
        "Viết báo cáo tuần",
    ]
    .iter()
    .enumerate()
    {
        app.store.add_task(task, NOW - HOUR + i as f64);
    }

    *app.agents.sessions.borrow_mut() = sessions();
    std::fs::write(home.join("codex-quota-cache.json"), codex_limits()).expect("a file");
    let claude = home.join("provider-account-quota-cache.json");
    std::fs::write(claude, claude_limits()).expect("a file");
    *app.agents.accounts.borrow_mut() = Limits::with_root(home.to_path_buf()).read(None, NOW);

    *app.media.now.borrow_mut() = Some(NowPlaying {
        title: "Đêm bên sông".to_string(),
        artist: "Ban nhạc Mẫu".to_string(),
        album: "Bài hát không có thật".to_string(),
        is_playing: true,
        duration: Some(247.0),
        elapsed: Some(96.0),
        ..NowPlaying::default()
    });
    app.media.fetched_at.set(NOW);
    let cover = png(400.0, 400.0, sunset);
    *app.media.artwork.borrow_mut() = NSImage::initWithData(NSImage::alloc(), &cover);

    let mut clock = app.focus.clock.get();
    clock.run = Run::Running {
        ends_at: NOW + 18.0 * MINUTE + 46.0,
    };
    clock.done = 1;
    app.focus.clock.set(clock);
    *app.system.reading.borrow_mut() = Some(reading());
}

fn sessions() -> Vec<Session> {
    let session = |project: &str, title: &str, status, detail: &str, ago: f64| Session {
        kind: AgentKind::Codex,
        id: project.to_string(),
        project: project.to_string(),
        cwd: String::new(),
        title: title.to_string(),
        status,
        detail: detail.to_string(),
        model: None,
        last_activity: UNIX_EPOCH + Duration::from_secs_f64(NOW - ago),
    };
    let asks = "Waiting for your answer";
    vec![
        session(
            "web-app",
            "Sửa lỗi đăng nhập",
            Status::Working,
            "Running shell",
            2.0,
        ),
        session(
            "api",
            "Viết test cho phần thanh toán",
            Status::WaitingForUser,
            asks,
            40.0,
        ),
        session(
            "docs",
            "Cập nhật hướng dẫn cài đặt",
            Status::Idle,
            "",
            11.0 * MINUTE,
        ),
        session("mobile", "Đổi màu nút chính", Status::Idle, "", HOUR),
    ]
}

fn codex_limits() -> String {
    let (short, week) = (NOW + 3.0 * HOUR, NOW + 80.0 * HOUR);
    format!(
        r#"{{"version":1,"quotas":{{"a":{{"shortPercent":35,"shortResetAt":{short},"weeklyPercent":52,"weeklyResetAt":{week},"updatedAt":{NOW}}}}}}}"#
    )
}

fn claude_limits() -> String {
    let (short, week) = (NOW + 1.3 * HOUR, NOW + 50.0 * HOUR);
    format!(
        r#"{{"version":1,"rows":{{"anthropic\u0000a":{{"fiveHourPercent":84,"fiveHourResetAt":{short},"weeklyPercent":41,"weeklyResetAt":{week},"updatedAt":{NOW}}}}}}}"#
    )
}

fn reading() -> Reading {
    let app = |path: &str, cpu: f64, memory: f64| AppUse {
        name: path
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .trim_end_matches(".app")
            .into(),
        bundle: Some(path.into()),
        cpu,
        memory: (memory * GB) as u64,
    };
    Reading {
        cores: 10,
        cpu: Some(0.23),
        gpu: Some(0.11),
        memory_used: (19.4 * GB) as u64,
        memory_total: (32.0 * GB) as u64,
        pressure: Pressure::Normal,
        disk_free: 412_000_000_000,
        disk_total: 994_000_000_000,
        network: Some((2_400_000.0, 186_000.0)),
        uptime: 76.0 * HOUR,
        apps: vec![
            app("/System/Applications/Photos.app", 0.082, 2.6),
            app("/System/Applications/Music.app", 0.047, 1.3),
            app("/System/Applications/Maps.app", 0.016, 0.42),
            app("/System/Applications/Mail.app", 0.008, 0.51),
            app("/System/Applications/Notes.app", 0.003, 0.24),
        ],
    }
}

fn notices(app: &App) -> Vec<(&'static str, Activity)> {
    let (sessions, accounts) = (sessions(), app.agents.accounts.borrow());
    let ids = |ids: &[&str]| -> HashSet<String> { ids.iter().map(|id| id.to_string()).collect() };
    let agent = |worked: &[&str], waited: &[&str]| {
        agents::news(&sessions, &ids(worked), &ids(waited)).expect("news about a session")
    };
    let mut clock = app.focus.clock.get();
    let over = focus::news(Phase::ShortBreak, &clock);
    clock.phase = Phase::ShortBreak;
    clock.run = Run::Running {
        ends_at: NOW + 5.0 * MINUTE,
    };
    let limit = |notice| agents::limit_activity(notice, &accounts, NOW);
    let white = Rgba::WHITE;
    vec![
        ("agent-waits", agent(&[], &[])),
        ("agent-done", agent(&["docs"], &["api"])),
        ("agents-done", agent(&["docs", "mobile"], &["api"])),
        ("focus-done", focus::news(Phase::Focus, &clock)),
        ("break-over", over),
        (
            "limit-near",
            limit(Notice::Nearly("Claude".to_string(), "5h", 84)),
        ),
        ("limit-back", limit(Notice::Back("Codex".to_string()))),
        (
            "copied",
            Activity::new("doc.on.clipboard.fill", white, "Copied"),
        ),
        (
            "volume",
            Activity::gauge("speaker.wave.2.fill", "62%", 0.62),
        ),
        ("brightness", Activity::gauge("sun.max.fill", "100%", 1.0)),
        (
            "headphones",
            Activity::new("headphones", white, "AirPods Pro"),
        ),
        ("charging", Activity::new("bolt.fill", GREEN, "82%")),
        (
            "battery-low",
            Activity::new("battery.25percent", RED, "10%"),
        ),
    ]
}

/// Files for the shelf: a report, a picture, two texts and a folder.
fn sample_files(mtm: MainThreadMarker, home: &Path) -> Vec<PathBuf> {
    let folder = home.join("files");
    let path = |name: &str| folder.join(name);
    std::fs::create_dir_all(path("Thiết kế")).expect("a folder");
    let write = |name: &str, bytes: &[u8]| std::fs::write(path(name), bytes).expect("a file");
    let page = Canvas::new(mtm, rect(0.0, 0.0, 300.0, 400.0));
    page.set_handler(Rc::new(Report));
    write(
        "Báo cáo quý 4.pdf",
        &page.dataWithPDFInsideRect(page.bounds()).to_vec(),
    );
    write("Hoàng hôn.png", &png(960.0, 640.0, sunset).to_vec());
    write(
        "Ghi chú họp.txt",
        "Gọi lại cho khách\nChốt lịch tuần sau\n".as_bytes(),
    );
    write("so-lieu.csv", b"thang,doanh thu\n10,120\n11,135\n12,150\n");
    [
        "Báo cáo quý 4.pdf",
        "Hoàng hôn.png",
        "Ghi chú họp.txt",
        "so-lieu.csv",
        "Thiết kế",
    ]
    .map(path)
    .to_vec()
}

struct Report;

impl Handler for Report {
    fn draw(&self, view: &Canvas, _dirty: NSRect) {
        fill_rrect(view.bounds(), 0.0, Rgba::WHITE);
        fill_rrect(
            rect(30.0, 34.0, 150.0, 18.0),
            0.0,
            Rgba(1.0, 0.54, 0.24, 1.0),
        );
        for i in 0..7 {
            let y = 86.0 + f64::from(i) * 18.0;
            let w = if i % 3 == 2 { 160.0 } else { 240.0 };
            fill_rrect(rect(30.0, y, w, 5.0), 0.0, Rgba::black(0.25));
        }
        for (i, h) in [50.0, 78.0, 64.0, 104.0, 128.0].into_iter().enumerate() {
            let bar = rect(34.0 + i as f64 * 48.0, 366.0 - h, 30.0, h);
            fill_rrect(bar, 0.0, Rgba(0.24, 0.58, 0.95, 1.0));
        }
        Text::new(14.0, Rgba::WHITE)
            .weight(Weight::Bold)
            .draw("Q4", rect(38.0, 34.0, 60.0, 18.0));
    }
}

fn png(w: f64, h: f64, draw: fn(NSRect)) -> Retained<NSData> {
    let rep = images::render(w as isize, h as isize, || draw(rect(0.0, 0.0, w, h)));
    rep.and_then(|rep| images::png_data(&rep))
        .expect("a picture")
}

/// A sun over water. The origin is at the bottom left.
fn sunset(r: NSRect) {
    let (w, h) = (r.size.width, r.size.height);
    fill_gradient(r, Rgba(0.99, 0.55, 0.38, 1.0), Rgba(0.36, 0.3, 0.58, 1.0));
    fill_circle(
        NSPoint::new(w * 0.55, h * 0.45),
        h * 0.16,
        Rgba(1.0, 0.87, 0.56, 1.0),
    );
    fill_rrect(
        rect(0.0, 0.0, w, h * 0.36),
        0.0,
        Rgba(0.17, 0.16, 0.34, 1.0),
    );
    for i in 0..5 {
        let y = h * (0.31 - f64::from(i) * 0.055);
        let half = w * (0.13 - f64::from(i) * 0.018);
        let streak = rect(w * 0.55 - half, y, half * 2.0, h * 0.012);
        fill_rrect(streak, 0.0, Rgba(1.0, 0.8, 0.55, 0.55));
    }
}
