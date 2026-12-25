//! Scans synthetic session files laid out the way Claude Code and Codex write them.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use agent_sessions::{AgentKind, Scanner, Session, Status};
use serde_json::{Value, json};

const TIME: &str = "2026-01-15T03:00:00.000Z";
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);

/// A throwaway directory holding a `claude` and a `codex` root.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "agent-sessions-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(name);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn scanner(&self) -> Scanner {
        Scanner::with_roots(self.0.join("claude"), self.0.join("codex"))
    }

    fn scan(&self) -> Vec<Session> {
        self.scanner().scan(SystemTime::now())
    }

    fn rollout(&self, name: &str) -> PathBuf {
        self.0.join(format!(
            "codex/sessions/2026/01/15/rollout-2026-01-15T10-00-00-{name}.jsonl"
        ))
    }

    fn transcript(&self, session: &str) -> PathBuf {
        self.0
            .join(format!("claude/projects/-work-shop/{session}.jsonl"))
    }

    fn file(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn append(path: &Path, lines: &[Value]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = File::options()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
}

fn set_age(path: &Path, age: Duration) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - age)
        .unwrap();
}

fn only(sessions: Vec<Session>) -> Session {
    assert_eq!(sessions.len(), 1, "{sessions:#?}");
    sessions.into_iter().next().unwrap()
}

fn state(session: &Session) -> (Status, &str) {
    (session.status, session.detail.as_str())
}

mod codex {
    use super::*;

    pub fn record(kind: &str, payload: Value) -> Value {
        json!({ "timestamp": TIME, "ordinal": 1, "type": kind, "payload": payload })
    }

    pub fn meta(thread: &str, cwd: &str) -> Value {
        record(
            "session_meta",
            json!({
                "id": thread, "session_id": thread, "timestamp": TIME, "cwd": cwd,
                "originator": "Codex Desktop", "source": "vscode", "thread_source": "user",
                "base_instructions": { "text": "You are a coding agent." },
            }),
        )
    }

    pub fn subagent_meta(thread: &str, parent: &str, cwd: &str) -> Value {
        let mut meta = meta(thread, cwd);
        meta["payload"]["parent_thread_id"] = json!(parent);
        meta["payload"]["thread_source"] = json!("subagent");
        meta
    }

    pub fn event(kind: &str) -> Value {
        record("event_msg", json!({ "type": kind, "turn_id": "turn-1" }))
    }

    pub fn turn_context(model: &str, cwd: &str) -> Value {
        record(
            "turn_context",
            json!({ "turn_id": "turn-1", "cwd": cwd, "approval_policy": "never", "model": model }),
        )
    }

    pub fn user_message(text: &str) -> Value {
        let item = json!({ "type": "UserMessage", "id": "item-1", "content": [{ "type": "text", "text": text }] });
        record(
            "event_msg",
            json!({ "type": "item_completed", "thread_id": "t", "turn_id": "turn-1", "item": item }),
        )
    }

    pub fn reasoning() -> Value {
        record(
            "response_item",
            json!({ "type": "reasoning", "id": "rs-1", "summary": [], "encrypted_content": "xxxx" }),
        )
    }

    pub fn final_answer() -> Value {
        let content = json!([{ "type": "output_text", "text": "Done." }]);
        record(
            "response_item",
            json!({ "type": "message", "role": "assistant", "phase": "final_answer", "content": content }),
        )
    }

    pub fn call(kind: &str, tool: &str, id: &str) -> Value {
        record(
            "response_item",
            json!({ "type": kind, "status": "completed", "call_id": id, "name": tool, "input": "run()" }),
        )
    }

    pub fn output(kind: &str, id: &str, text: &str) -> Value {
        record(
            "response_item",
            json!({ "type": kind, "call_id": id, "output": [{ "type": "input_text", "text": text }] }),
        )
    }

    pub fn start(thread: &str, cwd: &str, prompt: &str) -> Vec<Value> {
        vec![
            meta(thread, cwd),
            event("task_started"),
            turn_context("gpt-test-1", cwd),
            user_message(prompt),
        ]
    }

    #[test]
    fn turn_goes_from_thinking_to_tool_to_idle() {
        let home = Home::new();
        let path = home.rollout("thread-a");
        let mut scanner = home.scanner();

        append(
            &path,
            &start(
                "thread-a",
                "/work/shop",
                "Fix the login redirect\nand add a test",
            ),
        );
        let session = only(scanner.scan(SystemTime::now()));
        assert_eq!(session.kind, AgentKind::Codex);
        assert_eq!(session.id, "thread-a");
        assert_eq!(session.cwd, "/work/shop");
        assert_eq!(session.project, "shop");
        assert_eq!(session.title, "Fix the login redirect");
        assert_eq!(session.model.as_deref(), Some("gpt-test-1"));
        assert_eq!(state(&session), (Status::Working, "Thinking..."));

        append(
            &path,
            &[reasoning(), call("custom_tool_call", "exec", "call-1")],
        );
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Working, "Running exec")
        );

        append(
            &path,
            &[
                output("custom_tool_call_output", "call-1", "ok"),
                event("token_count"),
            ],
        );
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Working, "Thinking...")
        );

        append(&path, &[final_answer(), event("task_complete")]);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Idle, "")
        );
        // A scanner that starts now reads the same state from the tail.
        assert_eq!(state(&only(home.scan())), (Status::Idle, ""));

        append(
            &path,
            &[event("task_started"), call("function_call", "js", "call-2")],
        );
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Working, "Running js")
        );
        append(&path, &[event("turn_aborted")]);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Idle, "")
        );
    }

    #[test]
    fn thread_name_from_the_index_is_the_title() {
        let home = Home::new();
        append(
            &home.rollout("thread-a"),
            &start("thread-a", "/work/shop", "Fix the login redirect"),
        );
        append(
            &home.file("codex/session_index.jsonl"),
            &[
                json!({ "id": "thread-a", "thread_name": "Login", "updated_at": TIME }),
                json!({ "id": "thread-b", "thread_name": "Other thread", "updated_at": TIME }),
                json!({ "id": "thread-a", "thread_name": "Login redirect fix", "updated_at": TIME }),
            ],
        );
        assert_eq!(only(home.scan()).title, "Login redirect fix");
    }

    #[test]
    fn subagents_fold_into_the_thread_that_spawned_them() {
        let home = Home::new();
        let mut parent = start("parent", "/work/shop", "Split the work");
        parent.extend([final_answer(), event("task_complete")]);
        append(&home.rollout("parent"), &parent);
        set_age(&home.rollout("parent"), 5 * MINUTE);

        for child in ["child-1", "child-2", "child-3"] {
            let mut lines = vec![
                subagent_meta(child, "parent", "/work/shop"),
                event("task_started"),
            ];
            lines.extend([
                user_message("Do one part"),
                call("custom_tool_call", "exec", "call-1"),
            ]);
            append(&home.rollout(child), &lines);
        }
        append(
            &home.rollout("child-3"),
            &[
                output("custom_tool_call_output", "call-1", "ok"),
                event("task_complete"),
            ],
        );
        // The parent of this one has no recent rollout.
        append(
            &home.rollout("orphan"),
            &[
                subagent_meta("orphan", "gone", "/work/shop"),
                event("task_started"),
            ],
        );
        set_age(&home.rollout("child-1"), 2 * MINUTE);
        set_age(&home.rollout("child-2"), MINUTE);
        set_age(&home.rollout("child-3"), 3 * MINUTE);

        let session = only(home.scan());
        assert_eq!(session.id, "parent");
        assert_eq!(session.title, "Split the work");
        assert_eq!(state(&session), (Status::Working, "2 subagents working"));
        let age = SystemTime::now()
            .duration_since(session.last_activity)
            .unwrap();
        assert!(age >= MINUTE && age < 2 * MINUTE, "{age:?}");
    }

    #[test]
    fn unfinished_turn_without_a_writer_lock_goes_idle_after_a_quiet_period() {
        let home = Home::new();
        let mut lines = start("thread-a", "/work/shop", "Run the migration");
        lines.push(call("function_call", "sleep", "call-1"));
        append(&home.rollout("thread-a"), &lines);

        set_age(&home.rollout("thread-a"), 10 * MINUTE);
        assert_eq!(
            state(&only(home.scan())),
            (Status::Working, "Running sleep")
        );

        set_age(&home.rollout("thread-a"), 40 * MINUTE);
        assert_eq!(state(&only(home.scan())), (Status::Idle, ""));

        append(&home.file("codex/thread-writer-locks/thread-a.lock"), &[]);
        set_age(&home.rollout("thread-a"), 40 * MINUTE);
        assert_eq!(
            state(&only(home.scan())),
            (Status::Working, "Running sleep")
        );
    }

    #[test]
    fn unanswered_question_waits_for_the_user_once_the_turn_ends() {
        let home = Home::new();
        let path = home.rollout("thread-a");
        let mut scanner = home.scanner();
        let mut lines = start("thread-a", "/work/shop", "Pick a database");
        lines.push(call("function_call", "request_user_input_async", "call-1"));
        append(&path, &lines);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::WaitingForUser, "Waiting for your answer")
        );

        // The call returns at once and the agent keeps working.
        append(
            &path,
            &[
                output("function_call_output", "call-1", "{\"accepted\":true}"),
                reasoning(),
            ],
        );
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Working, "Thinking...")
        );

        append(&path, &[final_answer(), event("task_complete")]);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::WaitingForUser, "Waiting for your answer")
        );
        assert_eq!(
            state(&only(home.scan())),
            (Status::WaitingForUser, "Waiting for your answer")
        );

        append(
            &path,
            &[
                event("task_started"),
                user_message("Postgres"),
                reasoning(),
                event("task_complete"),
            ],
        );
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Idle, "")
        );
    }

    #[test]
    fn question_is_remembered_when_much_is_written_after_it() {
        let home = Home::new();
        let path = home.rollout("thread-a");
        let mut scanner = home.scanner();
        let mut lines = start("thread-a", "/work/shop", "Pick a database");
        lines.push(call("function_call", "request_user_input_async", "call-1"));
        lines.push(output("function_call_output", "call-1", "{}"));
        append(&path, &lines);
        scanner.scan(SystemTime::now());

        // A screenshot comes as one line.
        let screenshot = "A".repeat(1_500_000);
        append(
            &path,
            &[
                call("custom_tool_call", "exec", "call-2"),
                output("custom_tool_call_output", "call-2", &screenshot),
                final_answer(),
                event("task_complete"),
            ],
        );
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::WaitingForUser, "Waiting for your answer")
        );
    }

    #[test]
    fn message_appended_after_the_turn_keeps_the_thread_idle() {
        let home = Home::new();
        let path = home.rollout("thread-a");
        let mut scanner = home.scanner();
        let mut lines = start("thread-a", "/work/shop", "Split the work");
        lines.extend([final_answer(), event("task_complete")]);
        append(&path, &lines);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Idle, "")
        );

        // Enough of them that the turn end is no longer in the first tail window.
        let content = json!([{ "type": "input_text", "text": format!("<subagent_notification>{}", "n".repeat(1000)) }]);
        let notification = record(
            "response_item",
            json!({ "type": "message", "role": "user", "content": content }),
        );
        append(&path, &vec![notification; 80]);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Idle, "")
        );
        assert_eq!(state(&only(home.scan())), (Status::Idle, ""));
    }

    #[test]
    fn newest_segment_file_stands_for_the_thread() {
        let home = Home::new();
        let mut first = start("thread-a", "/work/shop", "Long running task");
        first.push(call("custom_tool_call", "exec", "call-1"));
        append(&home.rollout("thread-a"), &first);
        set_age(&home.rollout("thread-a"), 2 * HOUR);

        let segment = home.rollout("thread-a_segment-2");
        append(
            &segment,
            &[
                meta("thread-a", "/work/shop"),
                reasoning(),
                final_answer(),
                event("task_complete"),
            ],
        );
        set_age(&segment, MINUTE);

        let session = only(home.scan());
        assert_eq!(session.id, "thread-a");
        assert_eq!(state(&session), (Status::Idle, ""));
        assert!(
            SystemTime::now()
                .duration_since(session.last_activity)
                .unwrap()
                < 2 * MINUTE
        );
    }

    #[test]
    fn pending_call_is_remembered_when_later_lines_push_it_out_of_the_tail() {
        let home = Home::new();
        let path = home.rollout("thread-a");
        let mut scanner = home.scanner();
        let mut lines = start("thread-a", "/work/shop", "Watch the deploy");
        lines.push(call("function_call", "sleep", "sleep-1"));
        append(&path, &lines);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Working, "Running sleep")
        );

        let mut later = Vec::new();
        for index in 0..60 {
            let id = format!("call-{index}");
            later.push(call("custom_tool_call", "exec", &id));
            later.push(output("custom_tool_call_output", &id, &"x".repeat(2000)));
        }
        append(&path, &later);
        assert!(fs::metadata(&path).unwrap().len() > 100_000);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Working, "Running sleep")
        );
    }

    #[test]
    fn tail_inside_one_huge_line_counts_as_mid_turn() {
        let home = Home::new();
        let path = home.rollout("thread-a");
        let mut lines = start("thread-a", "/work/shop", "Take a screenshot");
        lines.push(call("custom_tool_call", "exec", "call-1"));
        lines.push(output(
            "custom_tool_call_output",
            "call-1",
            &"A".repeat(1_500_000),
        ));
        append(&path, &lines);

        let mut scanner = home.scanner();
        let session = only(scanner.scan(SystemTime::now()));
        assert_eq!(state(&session), (Status::Working, "Thinking..."));
        assert_eq!(session.title, "Take a screenshot");

        append(&path, &[final_answer(), event("task_complete")]);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Idle, "")
        );
        assert_eq!(state(&only(home.scan())), (Status::Idle, ""));
    }

    #[test]
    fn thread_without_any_turn_is_idle() {
        let home = Home::new();
        append(&home.rollout("thread-a"), &[meta("thread-a", "/work/shop")]);
        let session = only(home.scan());
        assert_eq!(state(&session), (Status::Idle, ""));
        assert_eq!(session.title, "");
    }

    #[test]
    fn half_written_line_is_read_once_it_is_complete() {
        let home = Home::new();
        let path = home.rollout("thread-a");
        let mut scanner = home.scanner();
        append(
            &path,
            &start("thread-a", "/work/shop", "Fix the login redirect"),
        );
        let line = format!("{}\n", event("task_complete"));
        let (head, rest) = line.split_at(20);

        File::options()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(head.as_bytes())
            .unwrap();
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Working, "Thinking...")
        );
        File::options()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(rest.as_bytes())
            .unwrap();
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Idle, "")
        );
    }
}

mod claude {
    use super::*;

    const CWD: &str = "/work/shop";

    pub fn line(kind: &str, message: Value) -> Value {
        json!({
            "parentUuid": null, "isSidechain": false, "type": kind, "message": message,
            "uuid": "uuid-1", "timestamp": TIME, "cwd": CWD, "sessionId": "s", "version": "2.1.0",
        })
    }

    pub fn user(content: Value) -> Value {
        line("user", json!({ "role": "user", "content": content }))
    }

    pub fn assistant(stop_reason: &str, content: Value) -> Value {
        let message = json!({ "role": "assistant", "model": "claude-test-1", "stop_reason": stop_reason, "content": content });
        line("assistant", message)
    }

    pub fn tool_use(id: &str, tool: &str) -> Value {
        assistant(
            "tool_use",
            json!([{ "type": "tool_use", "id": id, "name": tool, "input": {} }]),
        )
    }

    pub fn tool_result(id: &str) -> Value {
        user(json!([{ "type": "tool_result", "tool_use_id": id, "content": "ok" }]))
    }

    pub fn reply(text: &str) -> Value {
        assistant("end_turn", json!([{ "type": "text", "text": text }]))
    }

    #[test]
    fn turn_goes_from_thinking_to_tool_to_idle() {
        let home = Home::new();
        let path = home.transcript("session-a");
        let mut scanner = home.scanner();

        append(
            &path,
            &[
                json!({ "type": "queue-operation", "operation": "enqueue", "sessionId": "s" }),
                user(json!("Add a dark mode toggle")),
            ],
        );
        let session = only(scanner.scan(SystemTime::now()));
        assert_eq!(session.kind, AgentKind::ClaudeCode);
        assert_eq!(session.id, "session-a");
        assert_eq!(session.cwd, CWD);
        assert_eq!(session.project, "shop");
        assert_eq!(session.title, "Add a dark mode toggle");
        assert_eq!(session.model, None);
        assert_eq!(state(&session), (Status::Working, "Thinking..."));

        append(
            &path,
            &[
                assistant("tool_use", json!([{ "type": "thinking", "thinking": "" }])),
                tool_use("tool-1", "Bash"),
            ],
        );
        let session = only(scanner.scan(SystemTime::now()));
        assert_eq!(session.model.as_deref(), Some("claude-test-1"));
        assert_eq!(state(&session), (Status::Working, "Running Bash"));

        append(
            &path,
            &[
                tool_result("tool-1"),
                tool_use("tool-2", "mcp__ccd_turn__update_plan"),
            ],
        );
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Working, "Running update_plan")
        );

        append(&path, &[tool_result("tool-2")]);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Working, "Thinking...")
        );

        // The thinking line of the final message carries end_turn before the reply is written.
        append(
            &path,
            &[assistant(
                "end_turn",
                json!([{ "type": "thinking", "thinking": "" }]),
            )],
        );
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Working, "Thinking...")
        );

        append(
            &path,
            &[
                reply("Done."),
                json!({ "type": "last-prompt", "lastPrompt": "Add a dark mode toggle", "sessionId": "s" }),
            ],
        );
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Idle, "")
        );
        assert_eq!(state(&only(home.scan())), (Status::Idle, ""));

        let mut injected = user(json!([{ "type": "text", "text": "Context added by the tool" }]));
        injected["isMeta"] = json!(true);
        append(&path, &[injected]);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Idle, "")
        );
    }

    #[test]
    fn interruption_and_slash_command_output_end_the_turn() {
        let home = Home::new();
        let path = home.transcript("session-a");
        let mut scanner = home.scanner();

        append(
            &path,
            &[user(json!("Refactor the cart")), tool_use("tool-1", "Bash")],
        );
        append(
            &path,
            &[user(
                json!([{ "type": "text", "text": "[Request interrupted by user for tool use]" }]),
            )],
        );
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Idle, "")
        );

        append(&path, &[user(json!("Try again"))]);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Working, "Thinking...")
        );

        append(&path, &[reply("Done.")]);
        append(&path, &[user(json!("<command-name>/cost</command-name>"))]);
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Idle, "")
        );
        append(
            &path,
            &[user(json!(
                "<local-command-stdout>Total cost</local-command-stdout>"
            ))],
        );
        let session = only(scanner.scan(SystemTime::now()));
        assert_eq!(state(&session), (Status::Idle, ""));
        assert_eq!(session.title, "Refactor the cart");
    }

    #[test]
    fn question_and_plan_tools_wait_for_the_user() {
        let home = Home::new();
        let path = home.transcript("session-a");
        append(
            &path,
            &[
                user(json!("Plan the release")),
                tool_use("tool-1", "AskUserQuestion"),
            ],
        );
        assert_eq!(
            state(&only(home.scan())),
            (Status::WaitingForUser, "Waiting for your answer")
        );

        append(
            &path,
            &[tool_result("tool-1"), tool_use("tool-2", "ExitPlanMode")],
        );
        assert_eq!(
            state(&only(home.scan())),
            (Status::WaitingForUser, "Waiting for plan approval")
        );
    }

    #[test]
    fn custom_title_wins_and_last_prompt_fills_in_for_an_unreadable_head() {
        let home = Home::new();
        let path = home.transcript("session-a");
        // A first prompt with pasted images is one line far larger than the head that is read.
        let image =
            json!({ "type": "image", "source": { "type": "base64", "data": "A".repeat(200_000) } });
        append(
            &path,
            &[user(
                json!([image, { "type": "text", "text": "What is on this screenshot?" }]),
            )],
        );
        append(
            &path,
            &[
                json!({ "type": "last-prompt", "lastPrompt": "What is on this screenshot?", "sessionId": "s" }),
            ],
        );

        let mut scanner = home.scanner();
        let session = only(scanner.scan(SystemTime::now()));
        assert_eq!(session.title, "What is on this screenshot?");
        assert_eq!(session.cwd, CWD);
        assert_eq!(state(&session), (Status::Working, "Thinking..."));

        append(
            &path,
            &[
                json!({ "type": "custom-title", "customTitle": "Screenshot review", "sessionId": "s" }),
            ],
        );
        assert_eq!(
            only(scanner.scan(SystemTime::now())).title,
            "Screenshot review"
        );
    }

    #[test]
    fn sidechain_lines_and_subagent_files_are_not_sessions() {
        let home = Home::new();
        let mut sidechain = tool_use("tool-9", "Grep");
        sidechain["isSidechain"] = json!(true);
        append(
            &home.transcript("session-a"),
            &[user(json!("Audit the API")), reply("Done."), sidechain],
        );
        append(
            &home.file("claude/projects/-work-shop/session-a/subagents/agent-1.jsonl"),
            &[user(json!("Search"))],
        );

        assert_eq!(state(&only(home.scan())), (Status::Idle, ""));
    }

    #[test]
    fn huge_request_copies_do_not_hide_the_state() {
        let home = Home::new();
        let path = home.transcript("session-a");
        append(
            &path,
            &[
                user(json!("Summarise the logs")),
                tool_use("tool-1", "Read"),
            ],
        );
        // Written by hand because the real lines start with the type key.
        let blob = format!(
            r#"{{"type":"api-request-blob","hash":"h","message":{{"role":"user","content":"{}"}}}}"#,
            "B".repeat(150_000)
        );
        let mut file = File::options().append(true).open(&path).unwrap();
        writeln!(file, "{blob}\n{blob}").unwrap();

        assert_eq!(state(&only(home.scan())), (Status::Working, "Running Read"));
    }

    #[test]
    fn registry_reports_a_process_blocked_on_the_user() {
        let home = Home::new();
        let path = home.transcript("session-a");
        append(
            &path,
            &[
                user(json!("Clean the build directory")),
                tool_use("tool-1", "Bash"),
            ],
        );
        set_age(&path, 40 * MINUTE);
        assert_eq!(state(&only(home.scan())), (Status::Idle, ""));

        // A record whose process is gone says nothing.
        let stale = home.file("claude/sessions/99999999.json");
        append(
            &stale,
            &[
                json!({ "pid": 99999999, "sessionId": "session-a", "status": "waiting", "waitingFor": "approve Bash" }),
            ],
        );
        assert_eq!(state(&only(home.scan())), (Status::Idle, ""));

        let record = home.file(&format!("claude/sessions/{}.json", std::process::id()));
        let mut scanner = home.scanner();
        append(
            &record,
            &[
                json!({ "pid": std::process::id(), "sessionId": "session-a", "cwd": CWD, "status": "busy" }),
            ],
        );
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Working, "Running Bash")
        );

        fs::write(
            &record,
            json!({ "sessionId": "session-a", "status": "waiting", "waitingFor": "approve Bash" })
                .to_string(),
        )
        .unwrap();
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::WaitingForUser, "Waiting: approve Bash")
        );

        fs::remove_file(&record).unwrap();
        assert_eq!(
            state(&only(scanner.scan(SystemTime::now()))),
            (Status::Idle, "")
        );
    }
}

#[test]
fn sessions_come_newest_first_from_both_agents() {
    let home = Home::new();
    append(
        &home.rollout("thread-a"),
        &codex::start("thread-a", "/work/shop", "First"),
    );
    append(
        &home.transcript("session-b"),
        &[claude::user(json!("Second"))],
    );
    append(
        &home.rollout("thread-c"),
        &codex::start("thread-c", "/work/api", "Third"),
    );
    set_age(&home.rollout("thread-a"), 3 * HOUR);
    set_age(&home.transcript("session-b"), 2 * HOUR);
    set_age(&home.rollout("thread-c"), HOUR);

    let titles: Vec<String> = home
        .scan()
        .into_iter()
        .map(|session| session.title)
        .collect();
    assert_eq!(titles, ["Third", "Second", "First"]);
}

#[test]
fn old_and_compressed_files_are_left_out() {
    let home = Home::new();
    append(
        &home.rollout("thread-a"),
        &codex::start("thread-a", "/work/shop", "Recent"),
    );
    append(
        &home.rollout("thread-b"),
        &codex::start("thread-b", "/work/shop", "Yesterday"),
    );
    append(
        &home.transcript("session-c"),
        &[claude::user(json!("Last week"))],
    );
    set_age(&home.rollout("thread-a"), 23 * HOUR);
    set_age(&home.rollout("thread-b"), 25 * HOUR);
    set_age(&home.transcript("session-c"), 7 * 24 * HOUR);
    append(
        &home.file("codex/sessions/2026/01/15/rollout-2026-01-15T09-00-00-thread-d.jsonl.zst"),
        &[json!("not json lines")],
    );

    assert_eq!(only(home.scan()).title, "Recent");
}

#[test]
fn at_most_twenty_sessions_are_returned() {
    let home = Home::new();
    for index in 0..25u32 {
        let thread = format!("thread-{index:02}");
        append(
            &home.rollout(&thread),
            &codex::start(&thread, "/work/shop", &thread),
        );
        set_age(&home.rollout(&thread), MINUTE * index);
    }
    let sessions = home.scan();
    assert_eq!(sessions.len(), 20);
    assert_eq!(sessions[0].id, "thread-00");
    assert_eq!(sessions[19].id, "thread-19");
}

#[test]
fn file_added_to_an_already_listed_directory_is_found() {
    let home = Home::new();
    let mut scanner = home.scanner();
    // Far enough ahead that the directory listings are old enough to be cached.
    let later = || SystemTime::now() + HOUR;

    append(
        &home.rollout("thread-a"),
        &codex::start("thread-a", "/work/shop", "First"),
    );
    append(
        &home.transcript("session-a"),
        &[claude::user(json!("First"))],
    );
    assert_eq!(scanner.scan(later()).len(), 2);
    assert_eq!(scanner.scan(later()).len(), 2);

    append(
        &home.rollout("thread-b"),
        &codex::start("thread-b", "/work/shop", "Second"),
    );
    append(
        &home.transcript("session-b"),
        &[claude::user(json!("Second"))],
    );
    assert_eq!(scanner.scan(later()).len(), 4);

    fs::remove_file(home.rollout("thread-a")).unwrap();
    assert_eq!(scanner.scan(later()).len(), 3);
}

#[test]
fn old_directory_without_sessions_is_looked_at_once_a_minute() {
    let home = Home::new();
    let mut scanner = home.scanner();
    append(
        &home.file("codex/sessions/2026/01/15/rollout-2026-01-15T09-00-00-thread-d.jsonl.zst"),
        &[json!("not json lines")],
    );
    let later = SystemTime::now() + 2 * HOUR;
    assert!(scanner.scan(later).is_empty());

    append(
        &home.rollout("thread-a"),
        &codex::start("thread-a", "/work/shop", "Resumed"),
    );
    assert!(scanner.scan(later + MINUTE / 2).is_empty());
    assert_eq!(only(scanner.scan(later + 2 * MINUTE)).title, "Resumed");
}

#[test]
fn missing_directories_give_no_sessions() {
    let home = Home::new();
    assert!(home.scan().is_empty());
}
