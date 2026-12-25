//! Coding agents: their sessions, how much of their plans is used, the timer that looks again,
//! and the page that shows both.

use std::cell::{Cell, Ref, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::time::{Instant, SystemTime};

use agent_sessions::{
    Account, AgentKind, Limits, NEARLY_USED, Notice, Scanner, Session, Status, USED_UP, Watch,
};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplicationActivationOptions, NSBorderType, NSEvent, NSRunningApplication,
    NSScrollElasticity, NSScrollView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSTimer};

use crate::activity::{Activity, GREEN, ORANGE, RED, Standing, short};
use crate::app::{app, now};
use crate::classify::rel_time;
use crate::draw::{
    Rgba, Text, Weight, contains, draw_image, draw_symbol, fill_circle, fill_rrect, intersects,
    rect,
};
use crate::notch::{BODY_H, Notch, OPEN_W};
use crate::objc::{Canvas, Handler, local_time, ns, timer};
use crate::settings::{self, Flag};

// Codex keeps its session file open while it appends, and FSEvents reports a file only when it
// is closed. Progress inside a session is therefore found by looking again on a timer.
const PAGE_POLL_SECONDS: f64 = 2.0;
const CLOSED_POLL_SECONDS: f64 = 4.0;
const SAVER_POLL_SECONDS: f64 = 15.0;
/// The files with the plan limits change every few minutes.
const LIMITS_SECONDS: f64 = 60.0;

pub struct Agents {
    scanner: RefCell<Scanner>,
    sessions: RefCell<Vec<Session>>,
    /// Sessions that were working at the last scan, to notice when one finishes.
    working: RefCell<HashSet<String>>,
    scans: Cell<u32>,
    /// How long the last scan took.
    scan_ms: Cell<f64>,
    limits: RefCell<Limits>,
    accounts: RefCell<Vec<Account>>,
    watch: RefCell<Watch>,
    limits_read: Cell<f64>,
    page_visible: Cell<bool>,
    poll: RefCell<Option<Retained<NSTimer>>>,
    /// Seconds between scans. Zero while nothing needs them.
    interval: Cell<f64>,
}

impl Agents {
    pub fn new() -> Agents {
        Agents {
            scanner: RefCell::new(Scanner::new()),
            sessions: RefCell::new(Vec::new()),
            working: RefCell::new(HashSet::new()),
            scans: Cell::new(0),
            scan_ms: Cell::new(0.0),
            limits: RefCell::new(Limits::new()),
            accounts: RefCell::new(Vec::new()),
            watch: RefCell::new(Watch::default()),
            limits_read: Cell::new(0.0),
            page_visible: Cell::new(false),
            poll: RefCell::new(None),
            interval: Cell::new(0.0),
        }
    }

    pub fn sessions(&self) -> Ref<'_, Vec<Session>> {
        self.sessions.borrow()
    }

    /// How many times the session files were scanned since launch.
    pub fn scans(&self) -> u32 {
        self.scans.get()
    }

    pub fn scan_ms(&self) -> f64 {
        self.scan_ms.get()
    }

    /// Accounts whose plan limits are known.
    pub fn accounts(&self) -> Ref<'_, Vec<Account>> {
        self.accounts.borrow()
    }

    /// Tells whether an agents page is on screen, which needs the list to stay current.
    pub fn set_page_visible(&self, visible: bool) {
        if visible != self.page_visible.replace(visible) {
            self.refresh();
        }
    }

    // Scans often while the list is on screen, less often while only the closed notch shows
    // the count, once a minute while only the plan limits are watched, and never while nobody
    // can see the screen.
    fn schedule(&self) {
        let interval = if app().is_away() {
            0.0
        } else if self.page_visible.get() {
            PAGE_POLL_SECONDS
        } else if settings::get(Flag::AgentActivity) {
            if app().presence.saves_power() {
                SAVER_POLL_SECONDS
            } else {
                CLOSED_POLL_SECONDS
            }
        } else if settings::get(Flag::LimitActivity) {
            LIMITS_SECONDS
        } else {
            0.0
        };
        if interval == self.interval.replace(interval) {
            return;
        }
        let next = (interval > 0.0).then(|| timer(interval, true, || app().agents.refresh()));
        if let Some(old) = std::mem::replace(&mut *self.poll.borrow_mut(), next) {
            old.invalidate();
        }
    }

    /// Scans again and updates the closed notch and any open page.
    pub fn refresh(&self) {
        self.scans.set(self.scans.get() + 1);
        let started = Instant::now();
        let sessions = self.scanner.borrow_mut().scan(SystemTime::now());
        self.scan_ms.set(started.elapsed().as_secs_f64() * 1000.0);
        let working: HashSet<String> = sessions
            .iter()
            .filter(|s| s.status == Status::Working)
            .map(|s| s.id.clone())
            .collect();
        let finished: Vec<String> = {
            let before = self.working.borrow();
            sessions
                .iter()
                .filter(|s| s.status == Status::Idle && before.contains(&s.id))
                .map(|s| s.project.clone())
                .collect()
        };
        let waiting = sessions
            .iter()
            .filter(|s| s.status == Status::WaitingForUser)
            .count();
        let show = settings::get(Flag::AgentActivity);
        let waiting_activity = (show && waiting > 0)
            .then(|| Activity::new("exclamationmark.bubble.fill", ORANGE, waiting.to_string()));
        let working_activity = (show && !working.is_empty())
            .then(|| Activity::new("sparkles", Rgba::white(0.9), working.len().to_string()));
        self.schedule();
        *self.working.borrow_mut() = working;
        *self.sessions.borrow_mut() = sessions;

        let activities = &app().activities;
        activities.set_standing(Standing::AgentWaiting, waiting_activity);
        activities.set_standing(Standing::AgentWorking, working_activity);
        let done = match finished.as_slice() {
            [] => None,
            [project] => Some(short(project, 16)),
            several => Some(format!("{} done", several.len())),
        };
        if let (true, Some(done)) = (show, done) {
            activities.flash(Activity::new("checkmark.circle.fill", GREEN, done), 3.0);
        }
        self.refresh_limits();
        app().agents_changed();
    }

    fn refresh_limits(&self) {
        let now = now();
        // Two rounds of the timer can be a second closer together than its interval. A negative
        // age means that the clock was set back.
        let age = now - self.limits_read.get();
        if !self.page_visible.get() && (0.0..LIMITS_SECONDS - 2.0).contains(&age) {
            return;
        }
        self.limits_read.set(now);
        let logged = self.scanner.borrow().codex_limits();
        let accounts = self.limits.borrow_mut().read(logged, now);
        let news = self.watch.borrow_mut().news(&accounts, now);
        *self.accounts.borrow_mut() = accounts;
        if let (true, Some(news)) = (settings::get(Flag::LimitActivity), news) {
            app().activities.alert(limit_activity(news), 5.0);
        }
    }
}

fn limit_activity(news: Notice) -> Activity {
    match news {
        Notice::Nearly(account, window, percent) => Activity::new(
            "gauge.with.dots.needle.67percent",
            ORANGE,
            format!("{account} {window} {percent}%"),
        ),
        Notice::UsedUp(account, window) => Activity::new(
            "gauge.with.dots.needle.100percent",
            RED,
            format!("{account} {window} used up"),
        ),
        Notice::Back(account) => Activity::new(
            "gauge.with.dots.needle.0percent",
            GREEN,
            format!("{account} is back"),
        ),
    }
}

const HEADER_H: f64 = 26.0;
const ROW_H: f64 = 30.0;
const LIST_H: f64 = BODY_H - HEADER_H - 8.0;
/// Width of the column with the plan limits, which is there only when some are known.
const LIMITS_W: f64 = 212.0;
const MAX_ACCOUNTS: usize = 5;
/// Numbers older than this are drawn dimmer.
const STALE_SECONDS: f64 = 3600.0;

fn bundle_id(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::Codex => "com.openai.codex",
        AgentKind::ClaudeCode => "com.anthropic.claudefordesktop",
    }
}

pub struct AgentsPage {
    notch: Weak<Notch>,
    pub view: Retained<Canvas>,
    scroll: Retained<NSScrollView>,
    rows: Retained<Canvas>,
    hover: Cell<Option<usize>>,
    hover_account: Cell<Option<usize>>,
}

struct PageHandler(Weak<AgentsPage>);
struct RowsHandler(Weak<AgentsPage>);

impl Handler for PageHandler {
    fn draw(&self, _view: &Canvas, _dirty: NSRect) {
        if let Some(page) = self.0.upgrade() {
            page.draw_header();
            page.draw_limits();
        }
    }

    fn mouse_moved(&self, _view: &Canvas, p: NSPoint) {
        if let Some(page) = self.0.upgrade() {
            page.set_hover_account(page.account_at(p));
        }
    }

    fn mouse_exited(&self, _view: &Canvas) {
        if let Some(page) = self.0.upgrade() {
            page.set_hover_account(None);
        }
    }
}

/// When a limit resets, as short as its distance allows.
fn reset_time(at: f64, now: f64) -> String {
    let format = match (at - now) / 86_400.0 {
        ..1.0 => "HH:mm",
        ..7.0 => "EEE HH:mm",
        _ => "d MMM",
    };
    local_time(at, format)
}

/// Width of the session list.
fn list_w() -> f64 {
    if app().agents.accounts().is_empty() {
        OPEN_W
    } else {
        OPEN_W - LIMITS_W
    }
}

impl AgentsPage {
    fn draw_header(&self) {
        let app = app();
        let sessions = app.agents.sessions();
        let count = |status: Status| sessions.iter().filter(|s| s.status == status).count();
        let (working, waiting) = (count(Status::Working), count(Status::WaitingForUser));
        let mut parts = Vec::new();
        if waiting > 0 {
            parts.push(format!("{waiting} waiting for you"));
        }
        if working > 0 {
            parts.push(format!("{working} working"));
        }
        parts.push(match sessions.len() {
            1 => "1 session in the last 24 hours".to_string(),
            n => format!("{n} sessions in the last 24 hours"),
        });
        Text::new(11.0, Rgba::white(0.45)).draw(
            &parts.join("  \u{00b7}  "),
            rect(18.0, 7.0, list_w() - 36.0, 15.0),
        );
    }

    fn account_rect(index: usize) -> NSRect {
        let count = app().agents.accounts().len().clamp(1, MAX_ACCOUNTS);
        let height = (LIST_H / count as f64).min(ROW_H);
        let x = OPEN_W - LIMITS_W;
        rect(x, HEADER_H + index as f64 * height, LIMITS_W - 14.0, height)
    }

    fn account_at(&self, p: NSPoint) -> Option<usize> {
        let count = app().agents.accounts().len().min(MAX_ACCOUNTS);
        (0..count).find(|index| contains(Self::account_rect(*index), p))
    }

    fn set_hover_account(&self, index: Option<usize>) {
        if index != self.hover_account.replace(index) {
            self.view.setNeedsDisplay(true);
        }
    }

    fn draw_limits(&self) {
        let app = app();
        let accounts = app.agents.accounts();
        if accounts.is_empty() {
            return;
        }
        let (now, left) = (now(), OPEN_W - LIMITS_W);
        fill_rrect(
            rect(left - 1.0, 8.0, 1.0, BODY_H - 24.0),
            0.0,
            Rgba::white(0.1),
        );
        // The title gives way to the reset times of the account under the pointer.
        let title = match self.hover_account.get().and_then(|i| accounts.get(i)) {
            Some(account) => {
                let resets: Vec<String> = account
                    .windows
                    .iter()
                    .filter_map(|w| Some(format!("{} {}", w.label, reset_time(w.resets_at?, now))))
                    .collect();
                if resets.is_empty() {
                    "No reset time known".to_string()
                } else {
                    format!("Resets {}", resets.join(", "))
                }
            }
            None => "Plan limits".to_string(),
        };
        Text::new(10.5, Rgba::white(0.45))
            .tabular()
            .draw(&title, rect(left + 12.0, 7.0, LIMITS_W - 20.0, 15.0));
        for (index, account) in accounts.iter().take(MAX_ACCOUNTS).enumerate() {
            let r = Self::account_rect(index);
            let fresh = now - account.read_at < STALE_SECONDS;
            let ink = |alpha: f64| Rgba::white(if fresh { alpha } else { alpha * 0.55 });
            let cy = r.origin.y + r.size.height / 2.0;
            Text::new(11.0, ink(0.92))
                .weight(Weight::Semibold)
                .draw(&account.name(), rect(left + 12.0, cy - 8.0, 54.0, 15.0));
            let windows = &account.windows[..account.windows.len().min(2)];
            let area = LIMITS_W - 68.0 - 16.0;
            let gap = 10.0;
            let count = windows.len() as f64;
            let width = (area - gap * (count - 1.0)) / count;
            for (i, window) in windows.iter().enumerate() {
                let x = left + 68.0 + i as f64 * (width + gap);
                let color = if window.used >= USED_UP {
                    RED
                } else if window.used >= NEARLY_USED {
                    ORANGE
                } else {
                    ink(0.85)
                };
                Text::new(10.0, ink(0.45)).draw(window.label, rect(x, cy - 11.0, width, 13.0));
                Text::new(10.0, color)
                    .weight(Weight::Semibold)
                    .tabular()
                    .right()
                    .draw(
                        &format!("{}%", window.used as u32),
                        rect(x, cy - 11.0, width, 13.0),
                    );
                let bar = rect(x, cy + 4.0, width, 3.0);
                fill_rrect(bar, 1.5, Rgba::white(0.13));
                let share = (window.used / 100.0).clamp(0.0, 1.0);
                if share > 0.0 {
                    let filled = rect(x, bar.origin.y, (width * share).max(3.0), 3.0);
                    fill_rrect(filled, 1.5, color);
                }
            }
        }
    }
}

impl Handler for RowsHandler {
    fn draw(&self, _view: &Canvas, dirty: NSRect) {
        if let Some(page) = self.0.upgrade() {
            page.draw_rows(dirty);
        }
    }

    fn mouse_up(&self, _view: &Canvas, p: NSPoint, _ev: &NSEvent) {
        let Some(page) = self.0.upgrade() else { return };
        let Some(kind) = page
            .row_at(p)
            .and_then(|i| app().agents.sessions().get(i).map(|s| s.kind))
        else {
            return;
        };
        let running =
            NSRunningApplication::runningApplicationsWithBundleIdentifier(&ns(bundle_id(kind)));
        if let Some(target) = running.iter().next() {
            target.activateWithOptions(NSApplicationActivationOptions::empty());
            if let Some(notch) = page.notch.upgrade() {
                notch.close();
            }
        }
    }

    fn mouse_moved(&self, _view: &Canvas, p: NSPoint) {
        if let Some(page) = self.0.upgrade() {
            page.set_hover(page.row_at(p));
        }
    }

    fn mouse_exited(&self, _view: &Canvas) {
        if let Some(page) = self.0.upgrade() {
            page.set_hover(None);
        }
    }
}

impl AgentsPage {
    pub fn new(mtm: MainThreadMarker, notch: &Rc<Notch>) -> Rc<AgentsPage> {
        let view = Canvas::new(mtm, rect(0.0, notch.geom.strip_h(), OPEN_W, BODY_H));
        view.track_mouse();
        let scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            rect(0.0, HEADER_H, OPEN_W, LIST_H),
        );
        scroll.setDrawsBackground(false);
        scroll.setBorderType(NSBorderType::NoBorder);
        scroll.setHasVerticalScroller(false);
        scroll.setHasHorizontalScroller(false);
        scroll.setHorizontalScrollElasticity(NSScrollElasticity::None);
        let rows = Canvas::new(mtm, rect(0.0, 0.0, OPEN_W, LIST_H));
        rows.track_mouse();
        scroll.setDocumentView(Some(&rows));
        view.addSubview(&scroll);
        view.setHidden(true);

        let page = Rc::new(AgentsPage {
            notch: Rc::downgrade(notch),
            view,
            scroll,
            rows,
            hover: Cell::new(None),
            hover_account: Cell::new(None),
        });
        page.view
            .set_handler(Rc::new(PageHandler(Rc::downgrade(&page))));
        page.rows
            .set_handler(Rc::new(RowsHandler(Rc::downgrade(&page))));
        page
    }

    /// Fits the list to the current sessions and draws it again.
    pub fn reload(&self) {
        let height = (app().agents.sessions().len() as f64 * ROW_H).max(LIST_H);
        let width = list_w();
        self.scroll.setFrameSize(NSSize::new(width, LIST_H));
        self.rows.setFrameSize(NSSize::new(width, height));
        self.rows.setNeedsDisplay(true);
        self.view.setNeedsDisplay(true);
    }

    fn row_rect(index: usize) -> NSRect {
        rect(8.0, index as f64 * ROW_H, list_w() - 16.0, ROW_H - 2.0)
    }

    fn row_at(&self, p: NSPoint) -> Option<usize> {
        let index = (p.y / ROW_H).floor();
        if index < 0.0 {
            return None;
        }
        let index = index as usize;
        (index < app().agents.sessions().len() && contains(Self::row_rect(index), p))
            .then_some(index)
    }

    fn set_hover(&self, index: Option<usize>) {
        let old = self.hover.replace(index);
        if old != index {
            for row in [old, index].into_iter().flatten() {
                self.rows.setNeedsDisplayInRect(Self::row_rect(row));
            }
        }
    }

    fn draw_rows(&self, dirty: NSRect) {
        let app = app();
        let sessions = app.agents.sessions();
        let width = list_w();
        if sessions.is_empty() {
            Text::new(13.0, Rgba::white(0.85))
                .weight(Weight::Semibold)
                .center()
                .draw("No agent sessions", rect(0.0, 30.0, width, 18.0));
            Text::new(11.5, Rgba::white(0.45)).center().draw(
                "Codex and Claude Code sessions from the last 24 hours appear here.",
                rect(20.0, 52.0, width - 40.0, 16.0),
            );
            return;
        }
        let now = now();
        for (index, session) in sessions.iter().enumerate() {
            let r = Self::row_rect(index);
            if !intersects(r, dirty) {
                continue;
            }
            if self.hover.get() == Some(index) {
                fill_rrect(r, 8.0, Rgba::white(0.07));
            }
            let cy = r.origin.y + r.size.height / 2.0;
            let (dot, detail_color) = match session.status {
                Status::Working => (GREEN, Rgba::white(0.8)),
                Status::WaitingForUser => (ORANGE, ORANGE),
                Status::Idle => (Rgba::white(0.22), Rgba::white(0.38)),
            };
            fill_circle(NSPoint::new(22.0, cy), 3.5, dot);
            match app.cache.app_icon(bundle_id(session.kind)) {
                Some(icon) => draw_image(&icon, rect(34.0, cy - 8.0, 16.0, 16.0), 1.0),
                None => draw_symbol(
                    "terminal",
                    11.0,
                    Rgba::white(0.5),
                    rect(34.0, cy - 8.0, 16.0, 16.0),
                ),
            }

            let detail = match session.status {
                Status::Idle => {
                    let age = session
                        .last_activity
                        .duration_since(SystemTime::UNIX_EPOCH)
                        .map_or(now, |d| d.as_secs_f64());
                    rel_time(now, age)
                }
                _ => session.detail.clone(),
            };
            let detail_style = Text::new(11.0, detail_color).weight(Weight::Medium);
            let detail_w = detail_style.width(&detail).min(width * 0.33);
            let detail_x = width - 18.0 - detail_w;
            detail_style.draw(&detail, rect(detail_x, cy - 7.0, detail_w + 2.0, 15.0));

            let project_style = Text::new(12.0, Rgba::WHITE).weight(Weight::Semibold);
            let project_w = project_style.width(&session.project).min(width * 0.25);
            project_style.draw(
                &session.project,
                rect(58.0, cy - 8.0, project_w + 2.0, 16.0),
            );
            let title_x = 58.0 + project_w + 10.0;
            Text::new(12.0, Rgba::white(0.55)).draw(
                &session.title,
                rect(title_x, cy - 8.0, detail_x - 14.0 - title_x, 16.0),
            );
        }
    }
}
