//! Codex rollouts: `sessions/YYYY/MM/DD/rollout-<time>-<thread>[_<segment>].jsonl`.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

use crate::tail::{Fold, Follower, read_range};
use crate::tree::Tree;
use crate::{Account, AgentKind, Session, Stamp, Status, limits, set};

/// How far into a rollout the first line and the first user message are looked for. Session
/// metadata and injected instructions come first and take around 100 KB.
const HEAD: u64 = 256 * 1024;
const INDEX_TAIL: u64 = 256 * 1024;

pub(crate) struct Codex {
    sessions: PathBuf,
    locks: PathBuf,
    index: PathBuf,
    tree: Tree,
    rollouts: HashMap<PathBuf, Rollout>,
    names: HashMap<String, String>,
    names_stamp: Option<Stamp>,
}

#[derive(Default)]
struct Rollout {
    meta: Option<Meta>,
    prompt: Option<String>,
    /// Bytes of the head already searched for the first user message.
    prompt_searched: u64,
    turns: Follower<Turns>,
    mtime: Option<SystemTime>,
}

struct Meta {
    thread: String,
    parent: Option<String>,
    cwd: String,
}

impl Codex {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            sessions: dir.join("sessions"),
            locks: dir.join("thread-writer-locks"),
            index: dir.join("session_index.jsonl"),
            tree: Tree::default(),
            rollouts: HashMap::new(),
            names: HashMap::new(),
            names_stamp: None,
        }
    }

    pub fn scan(&mut self, now: SystemTime) -> Vec<Session> {
        self.refresh_names();
        // Old rollouts are compressed to `.jsonl.zst` and never appended to again, so only
        // `.jsonl` files can be active. A resumed thread keeps writing to its original file,
        // whatever day directory that is in.
        let mut recent = Vec::new();
        self.tree.visit(&self.sessions, 3, now, &mut |path| {
            if let Ok(meta) = fs::metadata(path) {
                let stamp = crate::stamp(&meta);
                if crate::is_recent(stamp.0, now) {
                    recent.push((path.to_owned(), stamp));
                }
            }
        });

        let mut rollouts = HashMap::with_capacity(recent.len());
        for (path, stamp) in recent {
            let mut rollout = self.rollouts.remove(&path).unwrap_or_default();
            rollout.mtime = Some(stamp.0);
            if rollout.turns.update(&path, stamp) {
                if rollout.meta.is_none() {
                    rollout.meta = read_meta(&path);
                }
                let head = stamp.1.min(HEAD);
                let unnamed_root = rollout.meta.as_ref().is_some_and(|meta| {
                    meta.parent.is_none() && !self.names.contains_key(&meta.thread)
                });
                if unnamed_root && rollout.prompt.is_none() && rollout.prompt_searched < head {
                    rollout.prompt = read_prompt(&path);
                    rollout.prompt_searched = head;
                }
            }
            rollouts.insert(path, rollout);
        }
        self.rollouts = rollouts;
        self.sessions_from_rollouts(now)
    }

    pub fn limits(&self) -> Option<Account> {
        let rollouts = self.rollouts.values();
        let logged = rollouts.filter_map(|rollout| rollout.turns.state.limits.clone());
        logged.max_by(|a, b| a.read_at.total_cmp(&b.read_at))
    }

    fn sessions_from_rollouts(&self, now: SystemTime) -> Vec<Session> {
        // A long thread continues in `<thread>_<segment>` files. The newest one is the live one.
        let mut threads: HashMap<&str, (&Meta, &Rollout)> = HashMap::new();
        for rollout in self.rollouts.values() {
            let Some(meta) = &rollout.meta else { continue };
            let newest = threads.entry(&meta.thread).or_insert((meta, rollout));
            if rollout.mtime > newest.1.mtime {
                *newest = (meta, rollout);
            }
        }

        let locked = self.locked_threads();
        let mut sessions: HashMap<&str, Session> = HashMap::new();
        let mut subagents = Vec::new();
        for (&thread, &(meta, rollout)) in &threads {
            let mtime = rollout.mtime.unwrap_or(now);
            let turns = &rollout.turns.state;
            let state = turns.status(rollout.turns.mid_file());
            let (status, detail) = crate::settle(state, locked.contains(thread), mtime, now);
            if meta.parent.is_some() {
                subagents.push((root_of(&threads, thread), mtime, status));
                continue;
            }
            let cwd = turns.cwd.as_deref().unwrap_or(&meta.cwd);
            let title = self.names.get(thread).or(rollout.prompt.as_ref());
            sessions.insert(
                thread,
                Session {
                    kind: AgentKind::Codex,
                    id: thread.to_owned(),
                    project: crate::project(cwd),
                    cwd: cwd.to_owned(),
                    title: title.cloned().unwrap_or_default(),
                    status,
                    detail,
                    model: turns.model.clone(),
                    last_activity: mtime,
                },
            );
        }

        let mut working: HashMap<&str, usize> = HashMap::new();
        for (root, mtime, status) in subagents {
            // A subagent whose parent has no recent rollout is not listed.
            let Some(session) = sessions.get_mut(root) else {
                continue;
            };
            session.last_activity = session.last_activity.max(mtime);
            if status == Status::Working {
                *working.entry(root).or_default() += 1;
            }
        }
        for (root, count) in working {
            let Some(session) = sessions.get_mut(root) else {
                continue;
            };
            if session.status != Status::Working {
                session.status = Status::Working;
                session.detail = match count {
                    1 => "1 subagent working".to_owned(),
                    _ => format!("{count} subagents working"),
                };
            }
        }
        sessions.into_values().collect()
    }

    /// Thread names the Codex app shows, from `session_index.jsonl`. Later lines win.
    fn refresh_names(&mut self) {
        let Ok(meta) = fs::metadata(&self.index) else {
            return;
        };
        let stamp = crate::stamp(&meta);
        if self.names_stamp == Some(stamp) {
            return;
        }
        let Ok(buf) = read_range(&self.index, stamp.1.saturating_sub(INDEX_TAIL), stamp.1) else {
            return;
        };
        self.names_stamp = Some(stamp);
        self.names.clear();
        for line in buf.split(|&b| b == b'\n') {
            let Ok(entry) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            if let (Some(id), Some(name)) = (entry["id"].as_str(), entry["thread_name"].as_str()) {
                self.names.insert(id.to_owned(), name.trim().to_owned());
            }
        }
    }

    /// Threads loaded in a running Codex process, which keeps
    /// `thread-writer-locks/<thread>.lock` for as long as it has the rollout open for writing.
    fn locked_threads(&self) -> HashSet<String> {
        let Ok(entries) = fs::read_dir(&self.locks) else {
            return HashSet::new();
        };
        let names = entries.flatten().map(|entry| entry.file_name());
        names
            .filter_map(|name| Some(name.to_str()?.strip_suffix(".lock")?.to_owned()))
            .collect()
    }
}

/// The topmost recent thread above a subagent.
fn root_of<'a>(
    threads: &HashMap<&'a str, (&'a Meta, &'a Rollout)>,
    mut thread: &'a str,
) -> &'a str {
    // Bounded so a parent cycle in bad data cannot loop.
    for _ in 0..8 {
        match threads
            .get(thread)
            .and_then(|(meta, _)| meta.parent.as_deref())
        {
            Some(parent) if threads.contains_key(parent) => thread = parent,
            _ => break,
        }
    }
    thread
}

fn read_meta(path: &Path) -> Option<Meta> {
    let mut line = Vec::new();
    BufReader::new(File::open(path).ok()?.take(HEAD))
        .read_until(b'\n', &mut line)
        .ok()?;
    let record: Value = serde_json::from_slice(&line).ok()?;
    let payload = &record["payload"];
    if record["type"] != "session_meta" {
        return None;
    }
    Some(Meta {
        thread: payload["id"].as_str()?.to_owned(),
        parent: payload["parent_thread_id"].as_str().map(str::to_owned),
        cwd: payload["cwd"].as_str().unwrap_or_default().to_owned(),
    })
}

fn read_prompt(path: &Path) -> Option<String> {
    let mut reader = BufReader::new(File::open(path).ok()?.take(HEAD));
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line).ok()? == 0 {
            return None;
        }
        let Ok(record) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let item = &record["payload"]["item"];
        if item["type"] == "UserMessage" {
            let text = item["content"]
                .as_array()?
                .iter()
                .find_map(|part| part["text"].as_str())?;
            return crate::title(text);
        }
    }
}

#[derive(Default)]
struct Turns {
    open: Option<bool>,
    /// Tool calls without an output yet, as (call id, tool name), oldest first.
    pending: Vec<(String, String)>,
    /// The agent asked the user something and no user message has followed.
    question: bool,
    model: Option<String>,
    cwd: Option<String>,
    /// The last plan limits that were logged.
    limits: Option<Account>,
}

impl Turns {
    fn status(&self, mid_file: bool) -> (Status, String) {
        let waiting = || (Status::WaitingForUser, "Waiting for your answer".to_owned());
        // An unsettled tail of a longer file ends in one huge line, which is only written mid-turn.
        if !self.open.unwrap_or(mid_file) {
            return if self.question {
                waiting()
            } else {
                (Status::Idle, String::new())
            };
        }
        match self.pending.last() {
            Some((_, tool)) if is_question(tool) => waiting(),
            Some((_, tool)) => (Status::Working, format!("Running {tool}")),
            None => (Status::Working, "Thinking...".to_owned()),
        }
    }

    /// Model output implies a running turn when the tail window started after `task_started`.
    fn assume_open(&mut self) {
        self.open.get_or_insert(true);
    }
}

fn is_question(tool: &str) -> bool {
    tool.starts_with("request_user_input")
}

impl Fold for Turns {
    fn line(&mut self, line: &[u8]) {
        let Ok(record) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        let payload = &record["payload"];
        let kind = payload["type"].as_str().unwrap_or_default();
        match record["type"].as_str().unwrap_or_default() {
            "event_msg" => match kind {
                "task_started" => self.open = Some(true),
                "task_complete" | "turn_aborted" => {
                    self.open = Some(false);
                    self.pending.clear();
                }
                "item_completed" if payload["item"]["type"] == "UserMessage" => {
                    self.question = false
                }
                "token_count" => {
                    self.assume_open();
                    if let Some(limits) = limits::from_rollout(&record) {
                        self.limits = Some(limits);
                    }
                }
                _ => {}
            },
            "response_item" => {
                // Notifications are appended as user messages while no turn is running.
                if kind != "message" || payload["role"] == "assistant" {
                    self.assume_open();
                }
                let Some(call) = payload["call_id"].as_str() else {
                    return;
                };
                if kind.ends_with("_output") {
                    self.pending.retain(|(id, _)| id != call);
                } else if kind.ends_with("_call") {
                    let tool = payload["name"]
                        .as_str()
                        .unwrap_or(kind.trim_end_matches("_call"));
                    self.question |= is_question(tool);
                    self.pending.push((call.to_owned(), tool.to_owned()));
                }
            }
            "turn_context" => {
                set(&mut self.model, &payload["model"]);
                set(&mut self.cwd, &payload["cwd"]);
            }
            "token_usage_record" => set(&mut self.model, &payload["model"]),
            _ => {}
        }
    }

    fn settled(&self) -> bool {
        self.open.is_some()
    }

    fn restart(&mut self) {
        self.open = None;
        self.pending.clear();
        self.question = false;
    }
}
