//! Long work lives on disk (agent-loop.md section E): the task file `<sessions>/<id>.task.md` of a conversation. It is written
//! by the daemon from the conversation's own state (the todo list, the calls made, the notes the model added), never by asking the
//! model to remember, and it is given back to the model as a note after a compaction and at the start of a continued turn.

use std::fmt::Write as _;

use super::state::SessionState;
use super::Agent;
use crate::protocol::{AgentEvent, Message, Role, Via};
use crate::session::TaskMeta;
use crate::todo::{TodoItem, TodoStatus};
use crate::util::truncate_str;

/// A turn that has run this many tool calls makes the file.
pub const LONG_TURN_CALLS: usize = 12;
/// The most the file holds; the list of steps gives way first.
pub const MAX_CHARS: usize = 6000;
const MAX_STEPS: usize = 40;
const MAX_NOTES: usize = 20;
const NOTE_CHARS: usize = 300;
const GOAL_CHARS: usize = 300;
const STEP_RESULT_CHARS: usize = 80;
const ARG_CHARS: usize = 60;
const MAX_FILES: usize = 30;
/// What the note after a compaction carries of the file.
pub const NOTE_FILE_CHARS: usize = 3000;
/// Bookkeeping calls: not steps of the work.
const NOT_STEPS: [&str; 4] = ["todo_write", "todo_read", "tool_search", "goal_end"];

/// The words of a note of the daemon that gives the file back.
pub const NOTE_LEAD: &str = "Where the work stands, from your task file (the summary above may be shorter). Do not redo a step listed as done.";
/// The last line of that note when the owner wrote again after the goal (agent-loop.md I.2).
pub const NOTE_NEWEST: &str = "The owner's newest message (the latest request) outranks the goal and every step above: do what it asks first.";
/// The note before a new message of the owner when the task file above names an older request (agent-loop.md I.2).
pub const NOTE_STALE: &str = "The task file above names an earlier request. The owner's newest message follows this note: it outranks the goal and every step in the task file; do what it asks first.";
/// The line of the file that names the owner's newest message.
const LATEST: &str = "Latest request: ";

/// An owner's own message: what a goal is made of.
fn is_owner(m: &Message) -> bool {
    m.is_user_turn() && matches!(m.via, Via::Text | Via::Voice | Via::Telegram | Via::Task)
}

/// The main argument of a call, short: `path`, `query`, `name`, `command`, `unit`, `url`, with its `action` in front.
fn call_summary(name: &str, input: &serde_json::Value) -> String {
    let text = |key: &str| input.get(key).and_then(|v| v.as_str()).map(|s| s.replace('\n', " "));
    let main = ["path", "query", "name", "command", "unit", "url", "window", "id"].iter().find_map(|k| text(k));
    let parts: Vec<String> = [text("action"), main].into_iter().flatten().collect();
    if parts.is_empty() {
        name.to_string()
    } else {
        format!("{name} {}", truncate_str(&parts.join(" "), ARG_CHARS))
    }
}

/// One line per call of `messages` that is a step of the work, oldest first, with the paths of the files its writes touched,
/// the newest first (context.md section 4.5).
fn steps(messages: &[Message]) -> (Vec<String>, Vec<String>) {
    let (mut lines, mut files) = (Vec::new(), Vec::new());
    for (i, m) in messages.iter().enumerate() {
        if m.role != Role::Assistant {
            continue;
        }
        for call in m.tool_calls.iter().filter(|c| !NOT_STEPS.contains(&c.name.as_str())) {
            let result = messages[i + 1..].iter().take_while(|r| r.role == Role::Tool).find(|r| r.tool_call_id.as_deref() == Some(call.id.as_str()));
            let (verdict, text) = match result {
                Some(r) => (if r.is_error { "error" } else { "ok" }, truncate_str(&r.content.replace('\n', " "), STEP_RESULT_CHARS).to_string()),
                None => ("no result", String::new()),
            };
            if verdict == "ok" && matches!(call.name.as_str(), "write_file" | "edit_file") {
                if let Some(path) = call.input.get("path").and_then(|p| p.as_str()) {
                    // A path written again moves to the end: the list is read newest first.
                    files.retain(|(p, _): &(String, String)| p != path);
                    files.push((path.to_string(), call.name.clone()));
                }
            }
            lines.push(if text.is_empty() { format!("{}: {verdict}", call_summary(&call.name, &call.input)) } else { format!("{}: {verdict} - {text}", call_summary(&call.name, &call.input)) });
        }
    }
    (lines, files.into_iter().rev().take(MAX_FILES).map(|(p, tool)| format!("{p} ({tool})")).collect())
}

/// The file's text (agent-loop.md E.1) for a conversation: its task state, its stored messages and its todo list. Not redacted.
pub fn render(task: &TaskMeta, messages: &[Message], todo: &[TodoItem]) -> String {
    render_within(task, messages, todo, MAX_CHARS)
}

/// `render` for at most `max_chars`: the oldest steps give way first, then the oldest notes; the goal, the open items and the
/// files stay (context.md section 4.5). The note of the daemon is rendered for its own size, never cut from the file's end.
pub fn render_within(task: &TaskMeta, messages: &[Message], todo: &[TodoItem], max_chars: usize) -> String {
    let work = &messages[task.since.min(messages.len())..];
    let (lines, files) = steps(work);
    let latest = latest_of(task, work);
    let list = |status: TodoStatus| -> Vec<String> { todo.iter().filter(|t| t.status == status).map(|t| format!("- {}", t.content)).collect() };
    let section = |items: Vec<String>| if items.is_empty() { "- (nothing open)".to_string() } else { items.join("\n") };
    let (mut keep, mut keep_notes) = (lines.len().min(MAX_STEPS), task.notes.len().min(MAX_NOTES));
    loop {
        let mut out = String::from("# Where it is\n");
        let _ = writeln!(out, "Goal: {}", truncate_str(task.goal.trim(), GOAL_CHARS).replace('\n', " "));
        if let Some(latest) = latest {
            let _ = writeln!(out, "{}", latest_line(latest));
        }
        // What is open and decided comes before the steps, so a cut never takes it (context.md section 4.5).
        let _ = write!(out, "## In progress\n{}\n## Left\n{}\n", section(list(TodoStatus::InProgress)), section(list(TodoStatus::Pending)));
        let notes = &task.notes[task.notes.len() - keep_notes..];
        let _ = write!(out, "## Decisions and notes\n{}\n", if notes.is_empty() { "- (none)".to_string() } else { notes.iter().map(|n| format!("- {n}")).collect::<Vec<_>>().join("\n") });
        let _ = write!(out, "## Files touched\n{}\n", if files.is_empty() { "- (none)".to_string() } else { files.iter().map(|f| format!("- {f}")).collect::<Vec<_>>().join("\n") });
        out.push_str("## Done\n");
        let skipped = lines.len() - keep;
        if skipped > 0 {
            let _ = writeln!(out, "- {skipped} earlier steps not listed");
        }
        if lines.is_empty() {
            out.push_str("- (no step yet)\n");
        }
        for (i, line) in lines.iter().enumerate().skip(skipped) {
            let _ = writeln!(out, "{}. {line}", i + 1);
        }
        // Over the size: the oldest steps give way first, then the oldest notes (the goal and the open items stay).
        if out.len() <= max_chars || (keep == 0 && keep_notes <= 1) {
            return out;
        }
        if keep > 0 {
            keep = keep.saturating_sub(5);
        } else {
            keep_notes -= 1;
        }
    }
}

/// The owner's newest message since the goal, when it is another one than the goal.
fn latest_of<'a>(task: &TaskMeta, work: &'a [Message]) -> Option<&'a str> {
    work.iter().rev().find(|m| is_owner(m)).map(|m| m.content.trim()).filter(|t| !t.is_empty() && *t != task.goal.trim())
}

fn latest_line(latest: &str) -> String {
    format!("{LATEST}{}", truncate_str(latest, GOAL_CHARS).replace('\n', " "))
}

/// The note that gives the file back to the model (agent-loop.md E.3); with a latest request it ends saying that it outranks the goal
/// (I.2).
pub fn note_text(file: &str) -> String {
    let newest = if file.contains(&format!("\n{LATEST}")) { format!("\n{NOTE_NEWEST}") } else { String::new() };
    format!("{NOTE_LEAD}\n{}{newest}", truncate_str(file.trim(), NOTE_FILE_CHARS))
}

/// A stored copy of the task note names the latest request `expected` (or, with none, names none).
fn copy_names(copy: &str, expected: Option<&str>) -> bool {
    match expected {
        Some(line) => copy.lines().any(|l| l == line),
        None => !copy.lines().any(|l| l.starts_with(LATEST)),
    }
}

/// What makes two notes the same one: their first 40 letters and digits, case ignored.
fn note_key(note: &str) -> String {
    note.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).take(40).collect()
}

impl Agent {
    /// The task file of a session, when it has one.
    pub async fn task_text(&self, session_id: &str) -> Option<String> {
        tokio::fs::read_to_string(self.store.task_path(session_id)).await.ok().filter(|t| !t.trim().is_empty())
    }

    /// The note that gives the file back (E.3), rendered for its own size (context.md section 4.5); `None` without a task.
    pub(super) async fn task_note(&self, state: &SessionState) -> Option<String> {
        let messages = state.messages.lock().await.clone();
        let meta = state.meta.lock().await;
        let task = meta.task.clone()?;
        let text = render_within(&task, &messages, &meta.todo, NOTE_FILE_CHARS.saturating_sub(NOTE_LEAD.len() + 1));
        drop(meta);
        Some(note_text(&self.redacted(&text)))
    }

    /// A copy of the note is in what the next request carries: the stored messages after the summary (context.md section 4.5).
    pub(super) async fn task_note_visible(&self, state: &SessionState) -> bool {
        let from = state.meta.lock().await.summary_upto.unwrap_or(0);
        state.messages.lock().await.iter().skip(from).any(|m| m.via == Via::Note && m.content.contains(NOTE_LEAD))
    }

    /// A new turn of the owner in a conversation with a task file (agent-loop.md I.2): the task note is stored BEFORE the owner's
    /// message `text`, rendered with it as the latest request, so the owner's words are read after the old plan. When the request
    /// already carries a copy (context.md section 4.5: once), a copy naming this message needs nothing and one naming an older message
    /// gets the short `NOTE_STALE` instead of a second copy. True when the turn needs no note at its first request; false without a
    /// task file or for a turn that is not the owner's.
    pub(super) async fn task_note_before(&self, session_id: &str, state: &SessionState, text: &str, via: Via) -> anyhow::Result<bool> {
        let incoming = Message::user(text.to_string()).with_via(via);
        if !is_owner(&incoming) {
            return Ok(false);
        }
        let mut messages = state.messages.lock().await.clone();
        messages.push(incoming);
        let (task, todo, from) = {
            let meta = state.meta.lock().await;
            let Some(task) = meta.task.clone() else { return Ok(false) };
            (task, meta.todo.clone(), meta.summary_upto.unwrap_or(0))
        };
        let expected = latest_of(&task, &messages[task.since.min(messages.len())..]).map(|l| self.redacted(&latest_line(l)));
        let copies: Vec<&Message> = messages.iter().skip(from).filter(|m| m.via == Via::Note && m.content.contains(NOTE_LEAD)).collect();
        let note = match copies.last() {
            Some(copy) if copy_names(&copy.content, expected.as_deref()) => return Ok(true),
            Some(_) => NOTE_STALE.to_string(),
            None => note_text(&self.redacted(&render_within(&task, &messages, &todo, NOTE_FILE_CHARS.saturating_sub(NOTE_LEAD.len() + 1)))),
        };
        let message = Message::user(format!("{}\n- {}", super::notes::HEADER, super::daemon_words::neutralise(note.trim()))).with_via(Via::Note);
        self.push_messages(session_id, state, vec![message]).await?;
        Ok(true)
    }

    pub(super) fn redacted(&self, text: &str) -> String {
        let text = match self.services.as_ref().and_then(|s| s.redact.read().ok().and_then(|r| r.clone())) {
            Some(redact) => redact(text),
            None => text.to_string(),
        };
        crate::secrets::scrub(&text)
    }

    /// Keep the file current. It is made when `turn_calls` reaches `LONG_TURN_CALLS`, or when `force` says a compaction is about
    /// to run; with one made, it is rewritten when its text changed. The goal is the newest owner message.
    pub(crate) async fn keep_task(&self, session_id: &str, state: &SessionState, turn_calls: usize, force: bool) {
        let messages = state.messages.lock().await.clone();
        let mut meta = state.meta.lock().await;
        if meta.task.is_none() {
            if turn_calls < LONG_TURN_CALLS && !force {
                return;
            }
            let Some(at) = messages.iter().rposition(is_owner) else { return };
            meta.task = Some(TaskMeta { goal: self.redacted(truncate_str(messages[at].content.trim(), GOAL_CHARS)), since: at, notes: Vec::new() });
            if let Err(e) = self.store.save_meta(&meta).await {
                tracing::warn!(session_id, "task state not stored: {e:#}");
            }
        }
        let Some(task) = meta.task.clone() else { return };
        let text = self.redacted(&render(&task, &messages, &meta.todo));
        drop(meta);
        let path = self.store.task_path(session_id);
        if tokio::fs::read_to_string(&path).await.ok().as_deref() == Some(text.as_str()) {
            return;
        }
        match crate::session::write_atomic(&path, text.as_bytes()).await {
            Ok(()) => {
                let _ = self.events.send(AgentEvent::TaskUpdated { session_id: session_id.into(), text });
            }
            Err(e) => tracing::warn!(session_id, "task file not written: {e:#}"),
        }
    }

    /// A note the model added with `todo_write`: kept in the task state (at most 20, 300 characters each, redacted).
    pub async fn add_task_note(&self, session_id: &str, note: &str) -> anyhow::Result<()> {
        let note = self.redacted(truncate_str(note.trim(), NOTE_CHARS)).replace('\n', " ");
        if note.is_empty() {
            return Ok(());
        }
        let state = self.state(session_id).await?;
        self.keep_task(session_id, &state, 0, true).await;
        {
            let mut meta = state.meta.lock().await;
            let Some(task) = meta.task.as_mut() else { return Ok(()) };
            // A note that starts as one already kept says it again, newer: it replaces it (context.md section 4.5).
            let key = note_key(&note);
            task.notes.retain(|n| note_key(n) != key);
            task.notes.push(note);
            let over = task.notes.len().saturating_sub(MAX_NOTES);
            task.notes.drain(..over);
            self.store.save_meta(&meta).await?;
        }
        self.keep_task(session_id, &state, 0, false).await;
        Ok(())
    }

    /// The turn is over: with it completed and nothing left open, the work is over and the file goes (agent-loop.md E.2).
    pub(crate) async fn finish_task(&self, session_id: &str, state: &SessionState, completed: bool) {
        if !completed {
            return;
        }
        let mut meta = state.meta.lock().await;
        if meta.task.is_none() || meta.todo.iter().any(|t| t.status != TodoStatus::Completed) {
            return;
        }
        meta.task = None;
        if let Err(e) = self.store.save_meta(&meta).await {
            tracing::warn!(session_id, "task state not cleared: {e:#}");
        }
        drop(meta);
        let _ = tokio::fs::remove_file(self.store.task_path(session_id)).await;
        let _ = self.events.send(AgentEvent::TaskUpdated { session_id: session_id.into(), text: String::new() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::ToolCall;
    use serde_json::json;

    fn exchange(id: &str, name: &str, input: serde_json::Value, result: &str, is_error: bool) -> Vec<Message> {
        let call = ToolCall { id: id.into(), name: name.into(), input };
        vec![Message::assistant("", vec![call.clone()]), Message::tool_result(&call, result, is_error)]
    }

    fn item(content: &str, status: TodoStatus) -> TodoItem {
        TodoItem { content: content.into(), status, priority: Default::default() }
    }

    #[test]
    fn the_file_lists_the_goal_the_steps_the_open_items_the_notes_and_the_files() {
        let mut messages = vec![Message::user("fix the nginx config")];
        messages.extend(exchange("1", "read_file", json!({"path": "/etc/nginx/nginx.conf"}), "worker_processes 1;\nevents {}", false));
        messages.extend(exchange("2", "package", json!({"action": "search", "name": "nginx"}), "boom", true));
        messages.extend(exchange("3", "edit_file", json!({"path": "/etc/nginx/nginx.conf"}), "edited", false));
        messages.extend(exchange("4", "todo_write", json!({"items": []}), "no todo list", false));
        let task = TaskMeta { goal: "fix the nginx config".into(), since: 0, notes: vec!["kept the old listen port because the firewall allows it".into()] };
        let todo = vec![item("test the config", TodoStatus::InProgress), item("reload nginx", TodoStatus::Pending), item("read it", TodoStatus::Completed)];
        let text = render(&task, &messages, &todo);
        // What is open and decided first, the steps last (context.md section 4.5).
        assert!(
            text.starts_with("# Where it is\nGoal: fix the nginx config\n## In progress\n- test the config\n## Left\n- reload nginx\n## Decisions and notes\n- kept the old listen port because the firewall allows it\n## Files touched\n- /etc/nginx/nginx.conf (edit_file)\n## Done\n"),
            "{text}"
        );
        assert!(text.contains("1. read_file /etc/nginx/nginx.conf: ok - worker_processes 1; events {}\n"), "{text}");
        assert!(text.contains("2. package search nginx: error - boom\n") && text.ends_with("3. edit_file /etc/nginx/nginx.conf: ok - edited\n"), "{text}");
        assert!(!text.contains("todo_write"), "the list is bookkeeping, not a step");
    }

    #[test]
    fn files_are_listed_newest_first_and_the_note_keeps_what_is_open() {
        let mut messages = vec![Message::user("a long job")];
        messages.extend(exchange("a", "write_file", json!({"path": "/w/a.cpp"}), "written", false));
        messages.extend(exchange("b", "write_file", json!({"path": "/w/b.cpp"}), "written", false));
        messages.extend(exchange("c", "edit_file", json!({"path": "/w/a.cpp"}), "edited", false));
        for i in 0..60 {
            messages.extend(exchange(&format!("r{i}"), "read_file", json!({"path": format!("/var/log/file-{i:03}.log")}), &"x".repeat(200), false));
        }
        let task = TaskMeta { goal: "a long job".into(), since: 0, notes: vec!["the build runs in the background".into()] };
        let todo = vec![item("M4b: launch the standalone and look at it", TodoStatus::Pending)];
        let file = render(&task, &messages, &todo);
        assert!(file.contains("## Files touched\n- /w/a.cpp (edit_file)\n- /w/b.cpp (write_file)\n## Done\n"), "a file written again is the newest: {file}");
        // The note is rendered for its own size: the steps give way, what is left and decided stays.
        let note = render_within(&task, &messages, &todo, 1_500);
        assert!(note.len() <= 1_500, "{} characters", note.len());
        assert!(note.contains("## Left\n- M4b: launch the standalone and look at it\n") && note.contains("- the build runs in the background\n"), "{note}");
        assert!(note.contains("earlier steps not listed") && note.contains("63. read_file /var/log/file-059.log"), "the newest step stays: {note}");
    }

    #[test]
    fn a_note_that_starts_like_a_kept_one_is_the_same_note() {
        let older = "Subagents stop at 25 model requests regardless of budget: give them narrow jobs (one file group, one build).";
        let newer = "Subagents stop at 25 model requests regardless of budget. Builds are slow: run them in the background.";
        assert_eq!(note_key(older), note_key(newer), "the session's notes 4 and 5");
        assert_ne!(note_key(older), note_key("Configure failure root cause: the project has LANGUAGES CXX only."));
        assert_eq!(note_key("  The  BUILD passed!"), note_key("the build passed"));
    }

    #[test]
    fn a_newer_owner_message_is_the_latest_request_and_the_goal_stays() {
        let mut messages = vec![Message::user("fix the nginx config")];
        messages.extend(exchange("1", "list_dir", json!({"path": "/etc"}), "a b c", false));
        messages.push(Message::user("also check the logs").with_via(Via::Voice));
        let task = TaskMeta { goal: "fix the nginx config".into(), since: 0, notes: vec![] };
        let text = render(&task, &messages, &[]);
        assert!(text.contains("Goal: fix the nginx config\nLatest request: also check the logs\n"), "{text}");
        assert!(text.contains("## In progress\n- (nothing open)\n## Left\n- (nothing open)\n"), "{text}");
    }

    #[test]
    fn the_file_is_cut_to_its_size_and_the_oldest_steps_go_first() {
        let mut messages = vec![Message::user("a long job")];
        for i in 0..60 {
            messages.extend(exchange(&format!("c{i}"), "read_file", json!({"path": format!("/var/log/file-{i:03}.log")}), &"x".repeat(200), false));
        }
        let task = TaskMeta { goal: "a long job".into(), since: 0, notes: (0..25).map(|i| format!("note {i} {}", "n".repeat(250))).collect() };
        let text = render(&task, &messages, &[]);
        assert!(text.len() <= MAX_CHARS, "{} characters", text.len());
        assert!(text.contains("note 24 ") && !text.contains("note 0 "), "the oldest notes go, the newest stays: {text}");
        // With few notes the steps are what is cut: the newest stay.
        let task = TaskMeta { goal: "a long job".into(), since: 0, notes: vec!["one note".into()] };
        let text = render(&task, &messages, &[]);
        assert!(text.len() <= MAX_CHARS && text.contains("earlier steps not listed") && text.contains("60. read_file /var/log/file-059.log"), "the newest step stays, the oldest go: {text}");
        assert!(text.contains("- one note"));
    }
}
