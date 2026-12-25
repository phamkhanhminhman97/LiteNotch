//! Claude Code transcripts: `projects/<encoded cwd>/<session>.jsonl`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

use crate::tail::{Fold, Follower, read_range};
use crate::tree::Tree;
use crate::{AgentKind, Session, Stamp, Status, set};

const HEAD: u64 = 64 * 1024;
/// The cap Claude Code itself applies when it reads a registry file.
const MAX_RECORD: u64 = 256 * 1024;
/// Copies of request bodies, hundreds of KB per line, with nothing needed here.
const REQUEST_LINE: &[u8] = br#"{"type":"api-request"#;

pub(crate) struct Claude {
    projects: PathBuf,
    registry: PathBuf,
    tree: Tree,
    transcripts: HashMap<PathBuf, Transcript>,
    records: HashMap<PathBuf, Record>,
}

#[derive(Default)]
struct Transcript {
    /// Working directory and first prompt, from the start of the file.
    cwd: Option<String>,
    prompt: Option<String>,
    head_searched: u64,
    turns: Follower<Turns>,
}

/// A running Claude Code process, from `sessions/<pid>.json`. The fields are the ones Claude
/// Code 2.1.306 reads back from these files. No live file was at hand to check them against.
struct Record {
    stamp: Stamp,
    pid: i32,
    session: String,
    /// Set while the process reports that it is blocked on the user.
    waiting: Option<String>,
}

impl Claude {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            projects: dir.join("projects"),
            registry: dir.join("sessions"),
            tree: Tree::default(),
            transcripts: HashMap::new(),
            records: HashMap::new(),
        }
    }

    pub fn scan(&mut self, now: SystemTime) -> Vec<Session> {
        self.refresh_records();
        let owners: HashMap<&str, &Record> = self
            .records
            .values()
            .filter(|record| process_alive(record.pid))
            .map(|record| (record.session.as_str(), record))
            .collect();

        let mut transcripts = HashMap::new();
        let mut sessions = Vec::new();
        // Depth 1 stops at `projects/<project>/`. Subagent transcripts sit further down and are
        // part of their session.
        self.tree.visit(&self.projects, 1, now, &mut |path| {
            let Ok(meta) = fs::metadata(path) else { return };
            let stamp = crate::stamp(&meta);
            if !crate::is_recent(stamp.0, now) {
                return;
            }
            let mut transcript = self.transcripts.remove(path).unwrap_or_default();
            if transcript.turns.update(path, stamp) {
                transcript.read_head(path, stamp.1);
            }
            let id = path.file_stem().unwrap_or_default().to_string_lossy();
            sessions.push(transcript.session(&id, stamp.0, owners.get(&*id).copied(), now));
            transcripts.insert(path.to_owned(), transcript);
        });
        self.transcripts = transcripts;
        sessions
    }

    fn refresh_records(&mut self) {
        let mut records = HashMap::new();
        for entry in fs::read_dir(&self.registry).into_iter().flatten().flatten() {
            let path = entry.path();
            let pid = path
                .file_stem()
                .and_then(|stem| stem.to_str()?.parse().ok());
            let is_json = path
                .extension()
                .is_some_and(|extension| extension == "json");
            let (Some(pid), true, Ok(meta)) = (pid, is_json, entry.metadata()) else {
                continue;
            };
            let stamp = crate::stamp(&meta);
            let record = match self.records.remove(&path) {
                Some(record) if record.stamp == stamp => Some(record),
                _ => read_record(&path, pid, stamp),
            };
            if let Some(record) = record {
                records.insert(path, record);
            }
        }
        self.records = records;
    }
}

impl Transcript {
    fn read_head(&mut self, path: &Path, len: u64) {
        let head = len.min(HEAD);
        // Searched again while a new file is still shorter than the head window.
        if self.prompt.is_some() || self.head_searched >= head {
            return;
        }
        self.head_searched = head;
        let Ok(buf) = read_range(path, 0, head) else {
            return;
        };
        for line in buf
            .split(|&b| b == b'\n')
            .filter(|line| !line.starts_with(REQUEST_LINE))
        {
            let Ok(record) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            if record["isSidechain"] == true {
                continue;
            }
            if self.cwd.is_none() {
                set(&mut self.cwd, &record["cwd"]);
            }
            if record["type"] == "user" && record["isMeta"] != true {
                self.prompt = texts(&record["message"]["content"])
                    .into_iter()
                    .find_map(crate::title);
                if self.prompt.is_some() {
                    return;
                }
            }
        }
    }

    fn session(
        &self,
        id: &str,
        mtime: SystemTime,
        owner: Option<&Record>,
        now: SystemTime,
    ) -> Session {
        let turns = &self.turns.state;
        let mut state = turns.status(self.turns.mid_file());
        if let Some(waiting) = owner.and_then(|record| record.waiting.as_ref()) {
            state = (Status::WaitingForUser, waiting.clone());
        }
        let (status, detail) = crate::settle(state, owner.is_some(), mtime, now);
        let cwd = self
            .cwd
            .as_deref()
            .or(turns.cwd.as_deref())
            .unwrap_or_default();
        let title = [
            &turns.custom_title,
            &turns.ai_title,
            &self.prompt,
            &turns.last_prompt,
        ]
        .into_iter()
        .find_map(|title| title.clone());
        Session {
            kind: AgentKind::ClaudeCode,
            id: id.to_owned(),
            project: crate::project(cwd),
            cwd: cwd.to_owned(),
            title: title.unwrap_or_default(),
            status,
            detail,
            model: turns.model.clone(),
            last_activity: mtime,
        }
    }
}

fn read_record(path: &Path, pid: i32, stamp: Stamp) -> Option<Record> {
    if stamp.1 > MAX_RECORD {
        return None;
    }
    let record: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let waiting = (record["status"] == "waiting").then(|| match record["waitingFor"].as_str() {
        Some(reason) if !reason.is_empty() => format!("Waiting: {reason}"),
        _ => "Waiting for you".to_owned(),
    });
    Some(Record {
        stamp,
        pid,
        session: record["sessionId"].as_str()?.to_owned(),
        waiting,
    })
}

fn process_alive(pid: i32) -> bool {
    unsafe extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    // SAFETY: signal 0 delivers nothing and only reports whether the process exists.
    pid > 0 && unsafe { kill(pid, 0) } == 0
}

/// Text parts of a message body, which is a string or a list of typed blocks.
fn texts(content: &Value) -> Vec<&str> {
    match content {
        Value::String(text) => vec![text],
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect(),
        _ => Vec::new(),
    }
}

#[derive(Default)]
struct Turns {
    busy: Option<bool>,
    /// Tool uses without a result yet, as (tool use id, tool name), oldest first.
    pending: Vec<(String, String)>,
    model: Option<String>,
    cwd: Option<String>,
    custom_title: Option<String>,
    ai_title: Option<String>,
    last_prompt: Option<String>,
}

impl Turns {
    fn status(&self, mid_file: bool) -> (Status, String) {
        // An unsettled tail of a longer file ends inside a request, which is mid-turn.
        if !self.busy.unwrap_or(mid_file) {
            return (Status::Idle, String::new());
        }
        match self.pending.last().map(|(_, tool)| tool.as_str()) {
            Some("AskUserQuestion") => {
                (Status::WaitingForUser, "Waiting for your answer".to_owned())
            }
            Some("ExitPlanMode") => (
                Status::WaitingForUser,
                "Waiting for plan approval".to_owned(),
            ),
            // MCP tools are named `mcp__<server>__<tool>`.
            Some(tool) => (
                Status::Working,
                format!("Running {}", tool.rsplit("__").next().unwrap_or(tool)),
            ),
            None => (Status::Working, "Thinking...".to_owned()),
        }
    }

    fn turn(&mut self, busy: bool) {
        self.busy = Some(busy);
        if !busy {
            self.pending.clear();
        }
    }

    fn message(&mut self, record: &Value) {
        set(&mut self.cwd, &record["cwd"]);
        let message = &record["message"];
        let blocks = message["content"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        match record["type"].as_str() {
            Some("assistant") => {
                if message["model"] != "<synthetic>" {
                    set(&mut self.model, &message["model"]);
                }
                for block in blocks.iter().filter(|block| block["type"] == "tool_use") {
                    if let (Some(id), Some(tool)) = (block["id"].as_str(), block["name"].as_str()) {
                        self.pending.push((id.to_owned(), tool.to_owned()));
                    }
                }
                // Each block of a message is its own line carrying the message's stop reason, so
                // the thinking line of a last message already says end_turn before the reply.
                let replied = blocks.iter().any(|block| block["type"] == "text");
                let stopped = message["stop_reason"]
                    .as_str()
                    .is_some_and(|reason| reason != "tool_use");
                self.turn(!(replied && stopped));
            }
            // Meta lines are context the tool injects, during a turn or outside one.
            Some("user") if record["isMeta"] != true => {
                for id in blocks
                    .iter()
                    .filter_map(|block| block["tool_use_id"].as_str())
                {
                    self.pending.retain(|(pending, _)| pending != id);
                }
                let texts = texts(&message["content"]);
                let starts = |prefixes: &[&str]| {
                    texts.iter().any(|text| {
                        prefixes
                            .iter()
                            .any(|prefix| text.trim_start().starts_with(prefix))
                    })
                };
                if starts(&["[Request interrupted", "<local-command-std"]) {
                    self.turn(false);
                // A slash command writes these before its output, with or without a model request.
                } else if !starts(&["<command-name>", "<local-command-caveat>"]) {
                    self.turn(true);
                }
            }
            Some("system") if record["subtype"] == "stop_hook_summary" => self.turn(false),
            _ => {}
        }
    }
}

impl Fold for Turns {
    fn line(&mut self, line: &[u8]) {
        if line.starts_with(REQUEST_LINE) {
            return;
        }
        let Ok(record) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        match record["type"].as_str().unwrap_or_default() {
            "custom-title" => set(&mut self.custom_title, &record["customTitle"]),
            "ai-title" => set(&mut self.ai_title, &record["aiTitle"]),
            "last-prompt" => {
                if let Some(prompt) = record["lastPrompt"].as_str().and_then(crate::title) {
                    self.last_prompt = Some(prompt);
                }
            }
            "assistant" | "user" | "system" if record["isSidechain"] != true => {
                self.message(&record)
            }
            _ => {}
        }
    }

    fn settled(&self) -> bool {
        self.busy.is_some()
    }

    fn restart(&mut self) {
        self.busy = None;
        self.pending.clear();
    }
}
