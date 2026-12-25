//! Prints the sessions found on this machine and how long a scan takes.

use std::hint::black_box;
use std::time::{Instant, SystemTime};

use agent_sessions::{AgentKind, Scanner, Status};

const REPEATS: u32 = 200;

fn main() {
    let mut scanner = Scanner::new();
    let now = SystemTime::now();

    let started = Instant::now();
    let sessions = scanner.scan(now);
    let first = started.elapsed();

    let started = Instant::now();
    for _ in 0..REPEATS {
        black_box(scanner.scan(SystemTime::now()));
    }
    let repeated = started.elapsed() / REPEATS;

    for session in &sessions {
        let agent = match session.kind {
            AgentKind::ClaudeCode => "claude",
            AgentKind::Codex => "codex",
        };
        let status = match session.status {
            Status::Working => "working",
            Status::WaitingForUser => "waiting",
            Status::Idle => "idle",
        };
        let age = now
            .duration_since(session.last_activity)
            .unwrap_or_default()
            .as_secs();
        let age = match age {
            0..60 => format!("{age}s"),
            60..3600 => format!("{}m", age / 60),
            _ => format!("{}h", age / 3600),
        };
        println!(
            "{agent:<6} {status:<7} {age:>4}  {:<20} {:<24} {}",
            session.project, session.detail, session.title
        );
        println!(
            "{:24}{} · {}",
            "",
            session.model.as_deref().unwrap_or("-"),
            session.id
        );
    }
    println!("\n{} sessions", sessions.len());
    println!("first scan: {first:.2?} (file contents may already be in the page cache)");
    println!("repeated scan: {repeated:.2?} (mean of {REPEATS})");
}
