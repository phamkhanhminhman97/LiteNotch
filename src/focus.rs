//! The focus timer and the to-do list, which share a page.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
    NSBorderType, NSEvent, NSScrollElasticity, NSScrollView, NSSound, NSTextField,
};
use objc2_foundation::{NSCalendar, NSDate, NSPoint, NSRect, NSSize, NSTimer};

use crate::activity::{Activity, GREEN, STALE_SECONDS, Standing};
use crate::app::{app, now};
use crate::card::{Act, Card};
use crate::draw::{
    Rgba, Text, Weight, contains, draw_symbol, fill_circle, fill_rrect, intersects, rect,
    stroke_arc, stroke_rrect,
};
use crate::menu::Menu;
use crate::notch::{BODY_H, Notch, OPEN_W, Page};
use crate::objc::{Canvas, Handler, Target, after, local_time, ns, text_field};
use crate::settings::{self, Flag, Number};
use crate::store::Task;

/// A round that rested this long is not continued. Friday's sessions do not count on Monday.
const ROUND_GAP_SECONDS: f64 = 4.0 * 3600.0;
/// How much the minus and plus buttons change the length of a focus session.
const STEP_MINUTES: isize = 5;
/// A task that was just ticked keeps its place this long, so that the next one does not slide
/// under the pointer and get ticked as well.
const SETTLE_SECONDS: f64 = 1.5;
/// How long the page offers to put a removed task back.
const UNDO_SECONDS: f64 = 8.0;
const TOMATO: Rgba = Rgba(1.0, 0.45, 0.35, 1.0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Phase::Focus => "Focus",
            Phase::ShortBreak => "Short break",
            Phase::LongBreak => "Long break",
        }
    }

    fn color(self) -> Rgba {
        if self == Phase::Focus { TOMATO } else { GREEN }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Run {
    Idle {
        /// Unix time at which the timer stopped.
        since: f64,
    },
    /// Ends at this Unix time, so the count stays right after the Mac slept or the app restarted.
    Running {
        ends_at: f64,
    },
    Paused {
        left: f64,
    },
}

/// How long the phases are, in minutes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Plan {
    pub focus: u32,
    pub short_break: u32,
    pub long_break: u32,
    /// Focus sessions before the break is a long one.
    pub round: u32,
}

impl Plan {
    fn load() -> Plan {
        let number = |n: Number| settings::number(n) as u32;
        Plan {
            focus: number(Number::FocusMinutes),
            short_break: number(Number::ShortBreakMinutes),
            long_break: number(Number::LongBreakMinutes),
            round: number(Number::Round),
        }
    }
}

/// The rules of the timer. The caller supplies the time.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Clock {
    pub phase: Phase,
    pub run: Run,
    /// Focus sessions finished in this round.
    pub done: u32,
    pub plan: Plan,
}

impl Clock {
    fn new(plan: Plan) -> Clock {
        Clock {
            phase: Phase::Focus,
            run: Run::Idle { since: 0.0 },
            done: 0,
            plan,
        }
    }

    fn length(&self) -> f64 {
        let minutes = match self.phase {
            Phase::Focus => self.plan.focus,
            Phase::ShortBreak => self.plan.short_break,
            Phase::LongBreak => self.plan.long_break,
        };
        f64::from(minutes) * 60.0
    }

    /// Number of the focus session that runs or comes next in this round.
    fn session(&self) -> u32 {
        self.done % self.plan.round + 1
    }

    pub fn left(&self, now: f64) -> f64 {
        match self.run {
            Run::Idle { .. } => self.length(),
            Run::Running { ends_at } => (ends_at - now).clamp(0.0, self.length()),
            Run::Paused { left } => left,
        }
    }

    /// Starts, pauses or resumes.
    fn toggle(&mut self, now: f64) {
        if matches!(self.run, Run::Idle { since } if now - since > ROUND_GAP_SECONDS) {
            self.done = 0;
        }
        self.run = match self.run {
            Run::Running { .. } => Run::Paused {
                left: self.left(now),
            },
            Run::Idle { .. } | Run::Paused { .. } => Run::Running {
                ends_at: now + self.left(now),
            },
        };
    }

    /// Goes back to the start of a focus session. A long break ends the round, even one that was
    /// cut short.
    fn stop(&mut self, now: f64) {
        if self.phase == Phase::LongBreak {
            self.done = 0;
        }
        self.phase = Phase::Focus;
        self.run = Run::Idle { since: now };
    }

    /// Moves to the next phase. A break starts by itself, a focus session waits to be started.
    /// A skipped focus session does not count towards the round.
    fn advance(&mut self, at: f64, completed: bool) {
        if self.phase == Phase::Focus {
            self.done += u32::from(completed);
            self.phase = if self.done >= self.plan.round {
                Phase::LongBreak
            } else {
                Phase::ShortBreak
            };
            self.run = Run::Running {
                ends_at: at + self.length(),
            };
        } else {
            self.stop(at);
        }
    }

    /// Ends every phase whose time has passed. Returns the last of them and when it ended.
    fn tick(&mut self, now: f64) -> Option<(Phase, f64)> {
        // More time left than the phase is long means that the clock of the Mac was set back.
        if let Run::Running { ends_at } = self.run
            && ends_at - now > self.length() + 1.0
        {
            self.run = Run::Running {
                ends_at: now + self.length(),
            };
        }
        let mut ended = None;
        while let Run::Running { ends_at } = self.run
            && ends_at <= now
        {
            ended = Some((self.phase, ends_at));
            self.advance(ends_at, true);
        }
        ended
    }

    /// One line that decode reads back after a restart. The plan has settings of its own.
    fn encode(&self) -> String {
        let (run, value) = match self.run {
            Run::Idle { since } => ("idle", since),
            Run::Running { ends_at } => ("running", ends_at),
            Run::Paused { left } => ("paused", left),
        };
        format!("{} {run} {value} {}", self.phase as u8, self.done)
    }

    fn decode(line: &str, plan: Plan) -> Option<Clock> {
        let mut words = line.split(' ');
        let phase = match words.next()? {
            "0" => Phase::Focus,
            "1" => Phase::ShortBreak,
            "2" => Phase::LongBreak,
            _ => return None,
        };
        let run = words.next()?;
        let value: f64 = words.next()?.parse().ok()?;
        let run = match run {
            "idle" => Run::Idle { since: value },
            "running" => Run::Running { ends_at: value },
            "paused" => Run::Paused { left: value },
            _ => return None,
        };
        Some(Clock {
            phase,
            run,
            done: words.next()?.parse().ok()?,
            plan,
        })
    }
}

fn clock_text(left: f64) -> String {
    let seconds = left.ceil() as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The closed notch counts whole minutes, and seconds once less than a minute is left.
fn short_text(left: f64) -> String {
    let seconds = left.ceil() as u64;
    if seconds >= 60 {
        format!("{}m", seconds.div_ceil(60))
    } else {
        clock_text(left)
    }
}

/// Seconds until the text for the time left reads differently.
fn next_change(left: f64, by_second: bool) -> f64 {
    let unit = if by_second || left <= 60.0 { 1.0 } else { 60.0 };
    left - unit * ((left / unit).ceil() - 1.0)
}

/// The running timer, shared by the pages and the closed notch.
pub struct Focus {
    pub(crate) clock: Cell<Clock>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    page_visible: Cell<bool>,
}

impl Focus {
    /// Continues a timer that was running when the app quit.
    pub fn load() -> Focus {
        let plan = Plan::load();
        let saved = settings::focus_state();
        Focus {
            clock: Cell::new(Clock::decode(&saved, plan).unwrap_or_else(|| Clock::new(plan))),
            timer: RefCell::new(None),
            page_visible: Cell::new(false),
        }
    }

    pub fn clock(&self) -> Clock {
        self.clock.get()
    }

    fn change(&self, f: impl FnOnce(&mut Clock)) {
        let mut clock = self.clock.get();
        f(&mut clock);
        self.clock.set(clock);
        self.save();
        self.refresh();
    }

    fn save(&self) {
        settings::set_focus_state(&self.clock.get().encode());
    }

    pub fn toggle(&self) {
        self.change(|clock| clock.toggle(now()));
    }

    /// Starts a session, unless one runs or waits already.
    pub fn start(&self) {
        if matches!(self.clock.get().run, Run::Idle { .. }) {
            self.toggle();
        }
    }

    pub fn stop(&self) {
        self.change(|clock| clock.stop(now()));
    }

    pub fn skip(&self) {
        self.change(|clock| clock.advance(now(), false));
    }

    pub fn skip_break(&self) {
        if self.clock.get().phase != Phase::Focus {
            self.skip();
        }
    }

    /// Takes over the lengths from the settings.
    pub fn plan_changed(&self) {
        self.change(|clock| clock.plan = Plan::load());
    }

    /// Tells whether a page with the full clock is on screen, which then counts every second.
    pub fn set_page_visible(&self, visible: bool) {
        if visible != self.page_visible.replace(visible) {
            self.refresh();
        }
    }

    /// Ends what is over, shows the time left, and sets the timer for the next change.
    /// NSTimer stands still while the Mac sleeps, so this also runs when the Mac wakes.
    pub fn refresh(&self) {
        let now = now();
        let mut clock = self.clock.get();
        let ended = clock.tick(now);
        if clock != self.clock.get() {
            self.clock.set(clock);
            self.save();
        }
        // Opening the Mac in the morning must not ring for last night's timer.
        if let Some((ended, at)) = ended
            && now - at < STALE_SECONDS
        {
            announce(ended, &clock);
        }
        let left = clock.left(now);
        let color = clock.phase.color();
        let app = app();
        let shown = settings::get(Flag::FocusActivity);
        app.activities.set_standing(
            Standing::Focus,
            match clock.run {
                _ if !shown => None,
                Run::Idle { .. } => None,
                Run::Running { .. } => {
                    Some(Activity::new("timer", color, short_text(left)).on(Page::Focus))
                }
                Run::Paused { .. } => Some(
                    Activity::new("pause.fill", Rgba::white(0.6), short_text(left)).on(Page::Focus),
                ),
            },
        );
        let next = matches!(clock.run, Run::Running { .. }).then(|| {
            let page_visible = self.page_visible.get();
            let wait = if app.is_away() || !(shown || page_visible) {
                left
            } else {
                next_change(left, page_visible)
            };
            // The slack puts the wake-up just past the moment the text changes.
            let timer = after(wait + 0.02, || crate::app::app().focus.refresh());
            timer.setTolerance(0.05);
            timer
        });
        if let Some(old) = std::mem::replace(&mut *self.timer.borrow_mut(), next) {
            old.invalidate();
        }
        app.focus_changed();
    }
}

/// Tells that a phase is over. The clock is in the next one already.
pub(crate) fn news(ended: Phase, clock: &Clock) -> Activity {
    let news = if ended == Phase::Focus {
        let detail = match clock.run {
            Run::Running { ends_at } => {
                let until = local_time(ends_at, "HH:mm");
                format!("{} until {until}", clock.phase.name())
            }
            _ => clock.phase.name().to_string(),
        };
        Activity::new("cup.and.saucer.fill", GREEN, "Break")
            .with(Card::new("Focus session done", detail).button("Skip Break", Act::SkipBreak))
    } else {
        let next = format!(
            "Session {} of {} is next",
            clock.session(),
            clock.plan.round
        );
        Activity::new("timer", TOMATO, "Focus")
            .with(Card::new("Break is over", next).button("Start", Act::StartFocus))
    };
    news.on(Page::Focus)
}

fn announce(ended: Phase, clock: &Clock) {
    if settings::get(Flag::FocusActivity) {
        app().activities.alert(news(ended, clock), 8.0);
    }
    if settings::get(Flag::FocusSound)
        && let Some(sound) = NSSound::soundNamed(&ns("Glass"))
    {
        sound.play();
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Button {
    Toggle,
    Stop,
    Skip,
    Less,
    More,
}

const RING: NSPoint = NSPoint::new(76.0, 78.0);
const RING_RADIUS: f64 = 52.0;
const TIMER_X: f64 = 150.0;
const DIVIDER_X: f64 = 342.0;
const LIST_X: f64 = 358.0;
const LIST_W: f64 = OPEN_W - LIST_X - 14.0;
const FIELD: (f64, f64, f64, f64) = (LIST_X, 8.0, LIST_W, 28.0);
/// Shown at the right end of the field after a task was removed.
const UNDO: (f64, f64, f64, f64) = (LIST_X + LIST_W - 54.0, 12.0, 50.0, 20.0);
const LIST_Y: f64 = 42.0;
const LIST_H: f64 = BODY_H - LIST_Y - 8.0;
const ROW_H: f64 = 26.0;

pub struct FocusPage {
    notch: Weak<Notch>,
    pub view: Retained<Canvas>,
    pub field: Retained<NSTextField>,
    field_delegate: OnceCell<Retained<Target>>,
    rows: Retained<Canvas>,
    tasks: RefCell<Vec<Task>>,
    can_undo: Cell<bool>,
    settle: RefCell<Option<Retained<NSTimer>>>,
    hover: Cell<Option<usize>>,
    pressed: Cell<Option<usize>>,
    menu: RefCell<Option<Menu>>,
}

struct PageHandler(Weak<FocusPage>);
struct RowsHandler(Weak<FocusPage>);

impl Handler for PageHandler {
    fn draw(&self, _view: &Canvas, _dirty: NSRect) {
        if let Some(page) = self.0.upgrade() {
            page.draw_timer();
            page.draw_field();
        }
    }

    fn mouse_up(&self, _view: &Canvas, p: NSPoint, _ev: &NSEvent) {
        let can_undo = self.0.upgrade().is_some_and(|page| page.can_undo.get());
        if can_undo && contains(rect(UNDO.0, UNDO.1, UNDO.2, UNDO.3), p) {
            app().store.restore_tasks();
            app().tasks_changed();
            return;
        }
        let focus = &app().focus;
        let clock = focus.clock();
        let Some((button, _)) = buttons(&clock).into_iter().find(|(_, r)| contains(*r, p)) else {
            return;
        };
        let step = |by: isize| {
            let minutes = clock.plan.focus as isize + by;
            settings::set_number(Number::FocusMinutes, minutes);
            focus.plan_changed();
        };
        match button {
            Button::Toggle => focus.toggle(),
            Button::Stop => focus.stop(),
            Button::Skip => focus.skip(),
            Button::Less => step(-STEP_MINUTES),
            Button::More => step(STEP_MINUTES),
        }
    }
}

impl Handler for RowsHandler {
    fn draw(&self, _view: &Canvas, dirty: NSRect) {
        if let Some(page) = self.0.upgrade() {
            page.draw_rows(dirty);
        }
    }

    fn mouse_down(&self, _view: &Canvas, p: NSPoint, _ev: &NSEvent) {
        if let Some(page) = self.0.upgrade() {
            page.pressed.set(page.task_at(p).map(|(index, _)| index));
        }
    }

    fn mouse_up(&self, _view: &Canvas, p: NSPoint, _ev: &NSEvent) {
        let Some(page) = self.0.upgrade() else { return };
        let pressed = page.pressed.take();
        let Some((index, task)) = page.task_at(p) else {
            return;
        };
        if pressed != Some(index) {
            return;
        }
        if contains(delete_rect(index), p) {
            app().store.remove_task(task.id, now());
            app().tasks_changed();
        } else {
            app().store.set_task_done(task.id, (!task.done).then(now));
            page.tasks.borrow_mut()[index].done = !task.done;
            page.rows.setNeedsDisplayInRect(row_rect(index));
            page.reload_in(SETTLE_SECONDS);
        }
    }

    fn right_down(&self, view: &Canvas, p: NSPoint, ev: &NSEvent) {
        if let Some(page) = self.0.upgrade() {
            page.show_menu(p, view, ev);
        }
    }

    fn mouse_moved(&self, _view: &Canvas, p: NSPoint) {
        if let Some(page) = self.0.upgrade() {
            page.set_hover(page.task_at(p).map(|(index, _)| index));
        }
    }

    fn mouse_exited(&self, _view: &Canvas) {
        if let Some(page) = self.0.upgrade() {
            page.set_hover(None);
        }
    }
}

/// The buttons the timer has in its current state.
fn buttons(clock: &Clock) -> Vec<(Button, NSRect)> {
    let mut out = vec![(Button::Toggle, rect(TIMER_X, 90.0, 86.0, 28.0))];
    if matches!(clock.run, Run::Idle { .. }) {
        if clock.phase == Phase::Focus {
            out.push((Button::Less, rect(TIMER_X, 56.0, 24.0, 22.0)));
            out.push((Button::More, rect(TIMER_X + 86.0, 56.0, 24.0, 22.0)));
        }
    } else {
        out.push((Button::Stop, rect(TIMER_X + 94.0, 90.0, 28.0, 28.0)));
        out.push((Button::Skip, rect(TIMER_X + 128.0, 90.0, 28.0, 28.0)));
    }
    out
}

fn row_rect(index: usize) -> NSRect {
    rect(0.0, index as f64 * ROW_H, LIST_W, ROW_H - 2.0)
}

fn delete_rect(index: usize) -> NSRect {
    let r = row_rect(index);
    rect(LIST_W - 26.0, r.origin.y, 26.0, r.size.height)
}

/// Unix time at which today began here.
fn today() -> f64 {
    NSCalendar::currentCalendar()
        .startOfDayForDate(&NSDate::dateWithTimeIntervalSince1970(now()))
        .timeIntervalSince1970()
}

impl FocusPage {
    pub fn new(mtm: MainThreadMarker, notch: &Rc<Notch>) -> Rc<FocusPage> {
        let view = Canvas::new(mtm, rect(0.0, notch.geom.strip_h(), OPEN_W, BODY_H));
        let field = text_field(mtm, "Add a task");
        field.setFrame(rect(
            FIELD.0 + 28.0,
            FIELD.1 + 6.0,
            FIELD.2 - 28.0 - UNDO.2 - 8.0,
            FIELD.3 - 11.0,
        ));
        let scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            rect(LIST_X, LIST_Y, LIST_W, LIST_H),
        );
        scroll.setDrawsBackground(false);
        scroll.setBorderType(NSBorderType::NoBorder);
        scroll.setHasVerticalScroller(false);
        scroll.setHasHorizontalScroller(false);
        scroll.setHorizontalScrollElasticity(NSScrollElasticity::None);
        let rows = Canvas::new(mtm, rect(0.0, 0.0, LIST_W, LIST_H));
        rows.track_mouse();
        scroll.setDocumentView(Some(&rows));
        view.addSubview(&field);
        view.addSubview(&scroll);
        view.setHidden(true);

        let page = Rc::new(FocusPage {
            notch: Rc::downgrade(notch),
            view,
            field,
            field_delegate: OnceCell::new(),
            rows,
            tasks: RefCell::new(Vec::new()),
            can_undo: Cell::new(false),
            settle: RefCell::new(None),
            hover: Cell::new(None),
            pressed: Cell::new(None),
            menu: RefCell::new(None),
        });
        page.view
            .set_handler(Rc::new(PageHandler(Rc::downgrade(&page))));
        page.rows
            .set_handler(Rc::new(RowsHandler(Rc::downgrade(&page))));
        let weak = Rc::downgrade(&page);
        let delegate = Target::text_delegate(
            mtm,
            || {},
            move |selector| weak.upgrade().is_some_and(|page| page.command(selector)),
        );
        let _: () = unsafe { msg_send![&*page.field, setDelegate: &*delegate] };
        let _ = page.field_delegate.set(delegate);
        page
    }

    /// Reads the tasks again and draws the page.
    pub fn reload(&self) {
        *self.tasks.borrow_mut() = app().store.tasks(today());
        let height = (self.tasks.borrow().len() as f64 * ROW_H).max(LIST_H);
        self.rows.setFrameSize(NSSize::new(LIST_W, height));
        self.rows.setNeedsDisplay(true);
        self.redraw_timer();
        let can_undo = app().store.has_removed_tasks(now() - UNDO_SECONDS);
        self.can_undo.set(can_undo);
        if can_undo {
            self.reload_in(UNDO_SECONDS);
        }
    }

    /// Reads the tasks again after a while, once however often this is called until then.
    fn reload_in(&self, seconds: f64) {
        let timer = after(seconds, || app().tasks_changed());
        if let Some(old) = self.settle.borrow_mut().replace(timer) {
            old.invalidate();
        }
    }

    pub fn redraw_timer(&self) {
        self.view.setNeedsDisplay(true);
    }

    fn command(&self, selector: Sel) -> bool {
        let text = self.field.stringValue().to_string();
        if selector == sel!(insertNewline:) {
            if app().store.add_task(&text, now()) {
                self.field.setStringValue(&ns(""));
                app().tasks_changed();
            }
            true
        } else if selector == sel!(cancelOperation:) {
            self.field.setStringValue(&ns(""));
            if text.is_empty()
                && let Some(notch) = self.notch.upgrade()
            {
                notch.close();
            }
            true
        } else {
            false
        }
    }

    fn task_at(&self, p: NSPoint) -> Option<(usize, Task)> {
        let index = (p.y / ROW_H).floor();
        if index < 0.0 || !contains(row_rect(index as usize), p) {
            return None;
        }
        let task = self.tasks.borrow().get(index as usize).cloned()?;
        Some((index as usize, task))
    }

    fn set_hover(&self, index: Option<usize>) {
        let old = self.hover.replace(index);
        if old != index {
            for row in [old, index].into_iter().flatten() {
                self.rows.setNeedsDisplayInRect(row_rect(row));
            }
        }
    }

    fn show_menu(&self, p: NSPoint, view: &Canvas, ev: &NSEvent) {
        let mut menu = Menu::new(view.mtm());
        if let Some((_, task)) = self.task_at(p) {
            let (id, text) = (task.id, task.text);
            menu.item("Copy", move || crate::clipboard::copy_text(&text));
            menu.item("Delete", move || {
                app().store.remove_task(id, now());
                app().tasks_changed();
            });
            menu.separator();
        }
        let done = self.tasks.borrow().iter().any(|task| task.done);
        menu.item("Clear Completed", || {
            app().store.remove_done_tasks(now());
            app().tasks_changed();
        })
        .setEnabled(done);
        match self.notch.upgrade() {
            Some(notch) => notch.track_menu(|| menu.popup(ev, view)),
            None => menu.popup(ev, view),
        }
        *self.menu.borrow_mut() = Some(menu);
    }

    fn draw_timer(&self) {
        let clock = app().focus.clock();
        let left = clock.left(now());
        let color = clock.phase.color();
        stroke_arc(RING, RING_RADIUS, 6.0, 1.0, Rgba::white(0.1));
        stroke_arc(RING, RING_RADIUS, 6.0, left / clock.length(), color);
        Text::new(24.0, Rgba::WHITE)
            .weight(Weight::Semibold)
            .tabular()
            .center()
            .draw(
                &clock_text(left),
                rect(RING.x - RING_RADIUS, RING.y - 15.0, RING_RADIUS * 2.0, 30.0),
            );

        Text::new(14.0, Rgba::WHITE)
            .weight(Weight::Semibold)
            .draw(clock.phase.name(), rect(TIMER_X, 32.0, 110.0, 19.0));
        for i in 0..clock.plan.round {
            let filled = i < clock.done;
            fill_circle(
                NSPoint::new(TIMER_X + 122.0 + f64::from(i) * 11.0, 42.0),
                3.0,
                if filled { TOMATO } else { Rgba::white(0.2) },
            );
        }
        let detail = Text::new(11.5, Rgba::white(0.5)).tabular();
        match clock.run {
            Run::Idle { .. } => detail.center().draw(
                &format!("{} min", clock.plan.focus),
                rect(TIMER_X + 24.0, 59.0, 62.0, 16.0),
            ),
            Run::Running { ends_at } => {
                let mut line = format!("Until {}", local_time(ends_at, "HH:mm"));
                if clock.phase == Phase::Focus {
                    let (session, round) = (clock.session(), clock.plan.round);
                    line = format!("{line}  \u{00b7}  session {session} of {round}");
                }
                detail.draw(&line, rect(TIMER_X, 59.0, 188.0, 16.0));
            }
            Run::Paused { .. } => detail.draw("Paused", rect(TIMER_X, 59.0, 160.0, 16.0)),
        }

        for (button, r) in buttons(&clock) {
            match button {
                Button::Toggle => {
                    fill_rrect(r, 14.0, color);
                    let label = match clock.run {
                        Run::Idle { .. } => "Start",
                        Run::Running { .. } => "Pause",
                        Run::Paused { .. } => "Resume",
                    };
                    Text::new(12.0, Rgba::black(0.85))
                        .weight(Weight::Semibold)
                        .center()
                        .draw(
                            label,
                            rect(r.origin.x, r.origin.y + 6.0, r.size.width, 16.0),
                        );
                }
                Button::Stop => icon_button("arrow.counterclockwise", r),
                Button::Skip => icon_button("forward.end.fill", r),
                Button::Less => icon_button("minus", r),
                Button::More => icon_button("plus", r),
            }
        }
        fill_rrect(
            rect(DIVIDER_X, 12.0, 1.0, BODY_H - 28.0),
            0.0,
            Rgba::white(0.1),
        );
    }

    fn draw_field(&self) {
        let r = rect(FIELD.0, FIELD.1, FIELD.2, FIELD.3);
        fill_rrect(r, 8.0, Rgba::white(0.09));
        draw_symbol(
            "plus",
            11.0,
            Rgba::white(0.5),
            rect(r.origin.x + 6.0, r.origin.y, 18.0, r.size.height),
        );
        if self.can_undo.get() {
            let r = rect(UNDO.0, UNDO.1, UNDO.2, UNDO.3);
            fill_rrect(r, 10.0, Rgba::white(0.16));
            Text::new(11.0, Rgba::white(0.9))
                .weight(Weight::Medium)
                .center()
                .draw(
                    "Undo",
                    rect(r.origin.x, r.origin.y + 3.0, r.size.width, 15.0),
                );
        }
    }

    fn draw_rows(&self, dirty: NSRect) {
        let tasks = self.tasks.borrow();
        if tasks.is_empty() {
            Text::new(11.5, Rgba::white(0.4)).center().draw(
                "Nothing to do yet",
                rect(0.0, LIST_H / 2.0 - 12.0, LIST_W, 16.0),
            );
            return;
        }
        for (index, task) in tasks.iter().enumerate() {
            let r = row_rect(index);
            if !intersects(r, dirty) {
                continue;
            }
            let hovered = self.hover.get() == Some(index);
            if hovered {
                fill_rrect(r, 7.0, Rgba::white(0.07));
            }
            let cy = r.origin.y + r.size.height / 2.0;
            let box_rect = rect(8.0, cy - 7.0, 14.0, 14.0);
            if task.done {
                draw_symbol("checkmark.circle.fill", 13.0, GREEN, box_rect);
            } else {
                stroke_rrect(box_rect, 7.0, Rgba::white(0.45), 1.5);
            }
            let style = if task.done {
                Text::new(12.0, Rgba::white(0.38)).strike()
            } else {
                Text::new(12.0, Rgba::white(0.92))
            };
            style.draw(&task.text, rect(30.0, cy - 8.0, LIST_W - 60.0, 16.0));
            if hovered {
                draw_symbol("xmark", 9.5, Rgba::white(0.55), delete_rect(index));
            }
        }
    }
}

fn icon_button(symbol: &str, r: NSRect) {
    fill_rrect(r, r.size.height / 2.0, Rgba::white(0.12));
    draw_symbol(symbol, 11.0, Rgba::white(0.9), r);
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: Plan = Plan {
        focus: 25,
        short_break: 5,
        long_break: 15,
        round: 4,
    };

    #[test]
    fn pauses_and_resumes() {
        let mut clock = Clock::new(PLAN);
        assert_eq!(clock.left(0.0), 1500.0);
        clock.toggle(0.0);
        assert_eq!(clock.left(100.0), 1400.0);
        clock.toggle(100.0);
        assert_eq!(clock.left(500.0), 1400.0);
        clock.toggle(500.0);
        assert_eq!(clock.left(600.0), 1300.0);
        clock.stop(600.0);
        assert_eq!(clock.run, Run::Idle { since: 600.0 });
        assert_eq!(clock.left(600.0), 1500.0);
    }

    #[test]
    fn a_paused_session_is_not_longer_than_the_plan() {
        let mut clock = Clock::new(Plan { focus: 50, ..PLAN });
        clock.toggle(0.0);
        clock.toggle(1.0);
        assert_eq!(clock.left(1.0), 2999.0);
        clock.plan = PLAN;
        assert_eq!(clock.left(1.0), 1500.0);
        clock.toggle(1.0);
        assert_eq!(clock.left(1.0), 1500.0);
    }

    #[test]
    fn a_round_ends_with_a_long_break() {
        let mut clock = Clock::new(PLAN);
        let mut now = 0.0;
        for session in 1..=PLAN.round {
            clock.toggle(now);
            now += 1500.0;
            assert_eq!(clock.tick(now), Some((Phase::Focus, now)));
            assert_eq!(clock.done, session);
            let long = session == PLAN.round;
            assert_eq!(
                clock.phase,
                if long {
                    Phase::LongBreak
                } else {
                    Phase::ShortBreak
                }
            );
            // The break runs by itself, and the next focus session waits.
            now += if long { 900.0 } else { 300.0 };
            assert!(clock.tick(now).is_some());
            let idle = Run::Idle { since: now };
            assert_eq!((clock.phase, clock.run), (Phase::Focus, idle));
        }
        assert_eq!(clock.done, 0);
    }

    /// A clock with the given number of finished sessions, and the time at which it stands.
    fn after_sessions(count: u32) -> (Clock, f64) {
        let mut clock = Clock::new(PLAN);
        let mut now = 0.0;
        for session in 1..=count {
            clock.toggle(now);
            now += 1500.0;
            clock.tick(now);
            if session < count {
                now += 300.0;
                clock.tick(now);
            }
        }
        (clock, now)
    }

    #[test]
    fn stopping_the_long_break_begins_a_new_round() {
        let (mut clock, now) = after_sessions(PLAN.round);
        assert_eq!(clock.phase, Phase::LongBreak);
        clock.stop(now + 60.0);
        assert_eq!(clock.done, 0);
        clock.toggle(now + 60.0);
        clock.tick(now + 1560.0);
        assert_eq!((clock.phase, clock.done), (Phase::ShortBreak, 1));
        // A short break is part of the round, whether or not it runs to its end.
        clock.stop(now + 1600.0);
        assert_eq!(clock.done, 1);
    }

    #[test]
    fn a_round_is_not_continued_after_hours() {
        let (mut clock, now) = after_sessions(3);
        clock.stop(now);
        let saved = clock.encode();
        for (hours, done) in [(1.0, 3), (60.0, 0)] {
            let mut clock = Clock::decode(&saved, PLAN).unwrap();
            clock.toggle(now + hours * 3600.0);
            assert_eq!(clock.done, done, "after {hours} hours");
        }
    }

    #[test]
    fn setting_the_clock_back_does_not_stretch_a_session() {
        let mut clock = Clock::new(PLAN);
        clock.toggle(10_000.0);
        assert_eq!(clock.tick(10_300.0), None);
        assert_eq!(clock.left(10_300.0), 1200.0);
        // An hour back. What was left before is not known here, so the session starts over at most.
        let now = 10_300.0 - 3600.0;
        assert_eq!(clock.left(now), 1500.0);
        assert_eq!(clock.tick(now), None);
        assert!(clock.tick(now + 1500.0).is_some());
    }

    #[test]
    fn a_skipped_session_does_not_count() {
        let mut clock = Clock::new(PLAN);
        clock.toggle(0.0);
        clock.advance(10.0, false);
        assert_eq!((clock.phase, clock.done), (Phase::ShortBreak, 0));
    }

    #[test]
    fn sleeping_past_the_break_lands_on_the_next_session() {
        let mut clock = Clock::new(PLAN);
        clock.toggle(0.0);
        assert_eq!(clock.tick(10_000.0), Some((Phase::ShortBreak, 1800.0)));
        let idle = Run::Idle { since: 1800.0 };
        assert_eq!((clock.phase, clock.run), (Phase::Focus, idle));
        assert_eq!(clock.done, 1);
        assert_eq!(clock.tick(20_000.0), None);
    }

    #[test]
    fn survives_a_restart() {
        let plan = Plan { focus: 50, ..PLAN };
        let mut clock = Clock::new(plan);
        assert_eq!(Clock::decode(&clock.encode(), plan), Some(clock));
        clock.toggle(1_766_650_000.25);
        clock.done = 3;
        assert_eq!(Clock::decode(&clock.encode(), plan), Some(clock));
        clock.toggle(1_766_650_100.5);
        assert_eq!(Clock::decode(&clock.encode(), plan), Some(clock));
        for bad in [
            "",
            "9 idle 0 0",
            "0 flying 0 0",
            "0 running soon 0",
            "0 idle 0",
        ] {
            assert_eq!(Clock::decode(bad, PLAN), None, "{bad}");
        }
    }

    #[test]
    fn follows_the_plan() {
        let mut clock = Clock::new(Plan {
            focus: 50,
            short_break: 10,
            long_break: 30,
            round: 2,
        });
        clock.toggle(0.0);
        clock.tick(3000.0);
        assert_eq!(
            (clock.phase, clock.left(3000.0)),
            (Phase::ShortBreak, 600.0)
        );
        clock.tick(3600.0);
        assert_eq!(clock.session(), 2);
        clock.toggle(3600.0);
        clock.tick(6600.0);
        assert_eq!(
            (clock.phase, clock.left(6600.0)),
            (Phase::LongBreak, 1800.0)
        );
        // A shorter break in the settings also ends the one that runs sooner.
        clock.plan.long_break = 20;
        clock.tick(6600.0);
        assert_eq!(clock.run, Run::Running { ends_at: 7800.0 });
    }

    #[test]
    fn tells_what_comes_next() {
        let mut clock = Clock::new(PLAN);
        clock.toggle(0.0);
        let (ended, _) = clock.tick(1500.0).unwrap();
        let card = news(ended, &clock).card.unwrap();
        assert_eq!(card.title, "Focus session done");
        assert!(
            card.detail.starts_with("Short break until "),
            "{}",
            card.detail
        );
        assert_eq!(card.button, Some(("Skip Break", Act::SkipBreak)));
        let (ended, _) = clock.tick(1800.0).unwrap();
        let card = news(ended, &clock).card.unwrap();
        assert_eq!(card.detail, "Session 2 of 4 is next");
        assert_eq!(card.button, Some(("Start", Act::StartFocus)));
    }

    #[test]
    fn wakes_when_the_text_changes() {
        assert_eq!(
            (short_text(1500.0), clock_text(1500.0)),
            ("25m".into(), "25:00".into())
        );
        assert_eq!(short_text(1440.4), "25m");
        assert_eq!(short_text(1440.0), "24m");
        assert_eq!(
            (short_text(60.0), short_text(59.0)),
            ("1m".into(), "0:59".into())
        );
        assert_eq!(short_text(8.1), "0:09");
        assert_eq!(next_change(1500.0, false), 60.0);
        assert_eq!(next_change(1470.0, false), 30.0);
        assert_eq!(next_change(60.0, false), 1.0);
        assert_eq!(next_change(1470.25, true), 0.25);
    }
}
