//! Lists local coding-agent sessions (Claude Code, Codex) from the files those tools write, and
//! how much of their plans is used.

mod claude;
mod codex;
mod limits;
mod tail;
mod tree;

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::Value;

pub use limits::{Account, Limits, NEARLY_USED, Notice, USED_UP, Watch, Window};

const WINDOW: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_SESSIONS: usize = 20;
/// A turn that looks unfinished is reported as idle once nothing vouches for a running process
/// and the file has been quiet this long. Agents do stay silent for up to an hour inside a live
/// turn (timers, long commands), so the age alone never decides.
const STALE_AFTER: Duration = Duration::from_secs(15 * 60);
const TITLE_CHARS: usize = 80;

/// Modification time and length, which together identify the content of an append-only file.
type Stamp = (SystemTime, u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentKind {
    ClaudeCode,
    Codex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The agent is producing output or running a tool.
    Working,
    /// The agent asked a question or needs an approval.
    WaitingForUser,
    /// The last turn finished and nothing has happened since.
    Idle,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub kind: AgentKind,
    pub id: String,
    /// Last path component of the working directory.
    pub project: String,
    pub cwd: String,
    /// Short human label, for example the first user prompt.
    pub title: String,
    pub status: Status,
    /// What the agent is doing right now, for example "Running bash".
    pub detail: String,
    pub model: Option<String>,
    pub last_activity: SystemTime,
}

pub struct Scanner {
    claude: claude::Claude,
    codex: codex::Codex,
}

impl Scanner {
    /// Uses ~/.claude and ~/.codex.
    pub fn new() -> Self {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        Self::with_roots(home.join(".claude"), home.join(".codex"))
    }

    pub fn with_roots(claude_dir: PathBuf, codex_dir: PathBuf) -> Self {
        Self {
            claude: claude::Claude::new(claude_dir),
            codex: codex::Codex::new(codex_dir),
        }
    }

    /// Sessions with activity in the 24 hours before `now`, newest first, at most 20.
    ///
    /// Codex subagent threads are folded into the thread that spawned them. Files unchanged since
    /// the previous call are not read again.
    pub fn scan(&mut self, now: SystemTime) -> Vec<Session> {
        let mut sessions = self.codex.scan(now);
        sessions.extend(self.claude.scan(now));
        // The id breaks ties so that the order does not change between scans.
        sessions.sort_by(|a, b| {
            b.last_activity
                .cmp(&a.last_activity)
                .then_with(|| a.id.cmp(&b.id))
        });
        sessions.truncate(MAX_SESSIONS);
        sessions
    }

    /// The plan limits in the newest Codex rollout that has any, as of the last scan.
    pub fn codex_limits(&self) -> Option<Account> {
        self.codex.limits()
    }
}

impl Default for Scanner {
    fn default() -> Self {
        Self::new()
    }
}

fn stamp(meta: &Metadata) -> Stamp {
    (
        meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        meta.len(),
    )
}

fn is_recent(mtime: SystemTime, now: SystemTime) -> bool {
    !now.duration_since(mtime).is_ok_and(|age| age > WINDOW)
}

fn project(cwd: &str) -> String {
    Path::new(cwd)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// First line of a prompt, cut for display. None for the markup the tools write in place of user
/// text (command wrappers, interruption notices).
fn title(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    if line.starts_with('<') || line.starts_with("[Request interrupted") {
        return None;
    }
    let mut title: String = line.chars().take(TITLE_CHARS).collect();
    if line.chars().nth(TITLE_CHARS).is_some() {
        title.push('…');
    }
    Some(title)
}

/// `owned` says a live process is known to hold the session.
fn settle(
    state: (Status, String),
    owned: bool,
    mtime: SystemTime,
    now: SystemTime,
) -> (Status, String) {
    let quiet = now.duration_since(mtime).is_ok_and(|age| age > STALE_AFTER);
    if state.0 == Status::Working && !owned && quiet {
        (Status::Idle, String::new())
    } else {
        state
    }
}

/// Stores a JSON string, allocating only when it differs from the current value.
fn set(slot: &mut Option<String>, value: &Value) {
    if let Some(value) = value.as_str()
        && slot.as_deref() != Some(value)
    {
        *slot = Some(value.to_owned());
    }
}
