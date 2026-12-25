//! Coding-agent sessions: the scanner state, the timer that scans again, and the page that lists them.

use std::cell::{Cell, Ref, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::time::SystemTime;

use agent_sessions::{AgentKind, Scanner, Session, Status};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplicationActivationOptions, NSBorderType, NSEvent, NSRunningApplication,
    NSScrollElasticity, NSScrollView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSTimer};

use crate::activity::{Activity, GREEN, ORANGE, short};
use crate::app::{app, now};
use crate::classify::rel_time;
use crate::draw::{
    Rgba, Text, Weight, contains, draw_image, draw_symbol, fill_circle, fill_rrect, intersects,
    rect,
};
use crate::notch::{BODY_H, Notch, OPEN_W};
use crate::objc::{Canvas, Handler, ns, timer};
use crate::settings::{self, Flag};

// Codex keeps its session file open while it appends, and FSEvents reports a file only when it
// is closed. Progress inside a session is therefore found by looking again on a timer.
const PAGE_POLL_SECONDS: f64 = 2.0;
const CLOSED_POLL_SECONDS: f64 = 4.0;

pub struct Agents {
    scanner: RefCell<Scanner>,
    sessions: RefCell<Vec<Session>>,
    /// Sessions that were working at the last scan, to notice when one finishes.
    working: RefCell<HashSet<String>>,
    scans: Cell<u32>,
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

    /// Tells whether an agents page is on screen, which needs the list to stay current.
    pub fn set_page_visible(&self, visible: bool) {
        if visible != self.page_visible.replace(visible) {
            self.refresh();
        }
    }

    // Scans often while the list is on screen, less often while only the closed notch shows
    // the count, and never while nothing displays the sessions.
    fn schedule(&self) {
        let interval = if self.page_visible.get() {
            PAGE_POLL_SECONDS
        } else if settings::get(Flag::AgentActivity) {
            CLOSED_POLL_SECONDS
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
        let sessions = self.scanner.borrow_mut().scan(SystemTime::now());
        let working: HashSet<String> = sessions
            .iter()
            .filter(|s| s.status == Status::Working)
            .map(|s| s.id.clone())
            .collect();
        let finished = {
            let before = self.working.borrow();
            sessions
                .iter()
                .find(|s| s.status == Status::Idle && before.contains(&s.id))
                .map(|s| s.project.clone())
        };
        let waiting = sessions
            .iter()
            .filter(|s| s.status == Status::WaitingForUser)
            .count();
        let standing = if waiting > 0 {
            Some(Activity::new(
                "exclamationmark.bubble.fill",
                ORANGE,
                waiting.to_string(),
            ))
        } else if !working.is_empty() {
            Some(Activity::new(
                "sparkles",
                Rgba::white(0.9),
                working.len().to_string(),
            ))
        } else {
            None
        };
        self.schedule();
        *self.working.borrow_mut() = working;
        *self.sessions.borrow_mut() = sessions;

        let show = settings::get(Flag::AgentActivity);
        app().activities.set_standing(standing.filter(|_| show));
        if let (true, Some(project)) = (show, finished) {
            app().activities.flash(
                Activity::new("checkmark.circle.fill", GREEN, short(&project, 16)),
                3.0,
            );
        }
        app().agents_changed();
    }
}

const HEADER_H: f64 = 26.0;
const ROW_H: f64 = 30.0;
const LIST_H: f64 = BODY_H - HEADER_H - 8.0;

fn bundle_id(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::Codex => "com.openai.codex",
        AgentKind::ClaudeCode => "com.anthropic.claudefordesktop",
    }
}

pub struct AgentsPage {
    notch: Weak<Notch>,
    pub view: Retained<Canvas>,
    rows: Retained<Canvas>,
    hover: Cell<Option<usize>>,
}

struct HeaderHandler;
struct RowsHandler(Weak<AgentsPage>);

impl Handler for HeaderHandler {
    fn draw(&self, _view: &Canvas, _dirty: NSRect) {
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
            rect(18.0, 7.0, OPEN_W - 36.0, 15.0),
        );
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
            rows,
            hover: Cell::new(None),
        });
        page.view.set_handler(Rc::new(HeaderHandler));
        page.rows
            .set_handler(Rc::new(RowsHandler(Rc::downgrade(&page))));
        page
    }

    /// Fits the list to the current sessions and draws it again.
    pub fn reload(&self) {
        let height = (app().agents.sessions().len() as f64 * ROW_H).max(LIST_H);
        self.rows.setFrameSize(NSSize::new(OPEN_W, height));
        self.rows.setNeedsDisplay(true);
        self.view.setNeedsDisplay(true);
    }

    fn row_rect(index: usize) -> NSRect {
        rect(8.0, index as f64 * ROW_H, OPEN_W - 16.0, ROW_H - 2.0)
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
        if sessions.is_empty() {
            Text::new(13.0, Rgba::white(0.85))
                .weight(Weight::Semibold)
                .center()
                .draw("No agent sessions", rect(0.0, 30.0, OPEN_W, 18.0));
            Text::new(11.5, Rgba::white(0.45)).center().draw(
                "Codex and Claude Code sessions from the last 24 hours appear here.",
                rect(40.0, 52.0, OPEN_W - 80.0, 16.0),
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
            let detail_w = detail_style.width(&detail).min(230.0);
            let detail_x = OPEN_W - 18.0 - detail_w;
            detail_style.draw(&detail, rect(detail_x, cy - 7.0, detail_w + 2.0, 15.0));

            let project_style = Text::new(12.0, Rgba::WHITE).weight(Weight::Semibold);
            let project_w = project_style.width(&session.project).min(170.0);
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
