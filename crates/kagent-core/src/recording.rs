//! Recorded sessions as tests (agent-loop.md section G): the format of a recording, the recorder that writes one while a
//! conversation has "Record for tests" on, and the export that redacts it. `replay.rs` runs one against today's loop.

use std::io::Write as _;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::protocol::{Message, Role, ToolCall, Via};

pub const FORMAT: &str = "kagent-recording";
pub const VERSION: u32 = 1;
/// What an export holds in place of the owner's own words, unless the owner confirmed them.
pub const WITHHELD: &str = "[owner text withheld]";

/// A recording: the owner's turns, the tools it used, and one step per model request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Recording {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub title: String,
    /// Where the conversation was held: `chat` or `voice` (what the owner's turns are told to be).
    #[serde(default)]
    pub origin: String,
    pub turns: Vec<RecTurn>,
    #[serde(default)]
    pub tools: Vec<RecTool>,
    pub steps: Vec<RecStep>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecTurn {
    pub text: String,
    #[serde(default)]
    pub via: Via,
}

/// What the replay needs to judge a call of this tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecTool {
    pub name: String,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub destructive: bool,
}

/// One model request: the tools declared, the messages the model received, its answer, and the result of each call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecStep {
    #[serde(default)]
    pub declared: Vec<String>,
    #[serde(default)]
    pub messages: Vec<Message>,
    pub response: RecResponse,
    #[serde(default)]
    pub results: Vec<RecResult>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecResponse {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub tool_calls: Vec<ToolCall>,
}

/// The result of one call as the model read it: its status (`ok`, `error`, `denied`, `notDone`, `shown`, `partial`) and its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecResult {
    pub id: String,
    pub name: String,
    #[serde(default = "ok")]
    pub status: String,
    pub content: String,
}

fn ok() -> String {
    "ok".into()
}

impl Recording {
    pub fn empty() -> Self {
        Self { format: FORMAT.into(), version: VERSION, title: String::new(), origin: "chat".into(), turns: Vec::new(), tools: Vec::new(), steps: Vec::new() }
    }

    /// Read a recording from JSON; a file that is not one says why.
    pub fn parse(text: &str) -> Result<Self, String> {
        let rec: Self = serde_json::from_str(text).map_err(|e| format!("not a recording: {e}"))?;
        if rec.format != FORMAT {
            return Err(format!("not a recording: format is \"{}\", not \"{FORMAT}\"", rec.format));
        }
        if rec.version != VERSION {
            return Err(format!("recording version {} is not read here (version {VERSION})", rec.version));
        }
        Ok(rec)
    }
}

/// The status word of a tool result message, from its text (the wording of agent-loop.md B.1).
pub fn status_of(message: &Message) -> &'static str {
    let text = message.content.trim_start();
    match (message.is_error, text) {
        (false, t) if t.starts_with("shown to the owner:") => "shown",
        (false, t) if t.starts_with("partly done:") => "partial",
        (false, _) => "ok",
        (true, t) if t.starts_with("not done:") => "notDone",
        (true, t) if t.starts_with("not executed:") => "denied",
        (true, _) => "error",
    }
}

/// What a line of the file on disk is.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Line {
    #[serde(rename_all = "camelCase")]
    Turn { text: String, via: Via },
    #[serde(rename_all = "camelCase")]
    Tool { name: String, read_only: bool, destructive: bool },
    #[serde(rename_all = "camelCase")]
    Step { declared: Vec<String>, messages: Vec<Message>, response: RecResponse },
    #[serde(rename_all = "camelCase")]
    Results { results: Vec<RecResult> },
}

/// Writes the recordings of the conversations that switched "Record for tests" on: `<dir>/<session>.jsonl`, one line per event.
pub struct Recorder {
    dir: PathBuf,
}

fn safe(id: &str) -> String {
    id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect()
}

impl Recorder {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn path(&self, session: &str) -> PathBuf {
        self.dir.join(format!("{}.jsonl", safe(session)))
    }

    fn append(&self, session: &str, line: &Line) {
        let result = (|| -> std::io::Result<()> {
            std::fs::create_dir_all(&self.dir)?;
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(self.path(session))?;
            let mut text = serde_json::to_string(line).map_err(std::io::Error::other)?;
            text.push('\n');
            f.write_all(text.as_bytes())
        })();
        if let Err(e) = result {
            tracing::warn!(session, "recording not written: {e}");
        }
    }

    pub fn turn(&self, session: &str, text: &str, via: Via) {
        self.append(session, &Line::Turn { text: text.into(), via });
    }

    pub fn step(&self, session: &str, declared: Vec<String>, messages: Vec<Message>, response: RecResponse) {
        self.append(session, &Line::Step { declared, messages, response });
    }

    pub fn results(&self, session: &str, results: Vec<RecResult>) {
        self.append(session, &Line::Results { results });
    }

    pub fn tool(&self, session: &str, name: &str, read_only: bool, destructive: bool) {
        self.append(session, &Line::Tool { name: name.into(), read_only, destructive });
    }

    /// The recording goes with the conversation.
    pub fn remove(&self, session: &str) {
        let _ = std::fs::remove_file(self.path(session));
    }

    /// The recording of a session, assembled from its file and redacted: secrets are replaced everywhere; the owner's own words
    /// are `WITHHELD` unless `owner_text` (the owner confirmed the export). `None` while nothing was recorded.
    pub fn export(&self, session: &str, title: &str, origin: &str, owner_text: bool) -> Option<Recording> {
        let raw = std::fs::read_to_string(self.path(session)).ok()?;
        let mut rec = Recording::empty();
        rec.title = crate::secrets::scrub(title);
        rec.origin = origin.into();
        for line in raw.lines().filter(|l| !l.trim().is_empty()) {
            match serde_json::from_str::<Line>(line) {
                Ok(Line::Turn { text, via }) => rec.turns.push(RecTurn { text, via }),
                Ok(Line::Tool { name, read_only, destructive }) => {
                    if !rec.tools.iter().any(|t| t.name == name) {
                        rec.tools.push(RecTool { name, read_only, destructive });
                    }
                }
                Ok(Line::Step { declared, messages, response }) => rec.steps.push(RecStep { declared, messages, response, results: Vec::new() }),
                Ok(Line::Results { results }) => {
                    if let Some(step) = rec.steps.last_mut() {
                        step.results.extend(results);
                    }
                }
                Err(_) => {}
            }
        }
        (!rec.steps.is_empty() || !rec.turns.is_empty()).then(|| redact(rec, owner_text))
    }
}

/// `secrets::scrub` over every string of a JSON value (recordings here, the export of a run in the daemon).
pub fn scrub_value(v: &mut Value) {
    match v {
        Value::String(s) => *s = crate::secrets::scrub(s),
        Value::Array(a) => a.iter_mut().for_each(scrub_value),
        Value::Object(o) => o.values_mut().for_each(scrub_value),
        _ => {}
    }
}

fn owner_words(m: &Message) -> bool {
    m.role == Role::User && matches!(m.via, Via::Text | Via::Voice | Via::Telegram | Via::Task)
}

/// Secrets out of every text; the owner's own words out too, unless confirmed.
pub fn redact(mut rec: Recording, owner_text: bool) -> Recording {
    let clean = |s: &str| crate::secrets::scrub(s);
    for turn in &mut rec.turns {
        turn.text = if owner_text { clean(&turn.text) } else { WITHHELD.into() };
    }
    for step in &mut rec.steps {
        for m in &mut step.messages {
            m.content = if owner_words(m) && !owner_text { WITHHELD.into() } else { clean(&m.content) };
            for call in &mut m.tool_calls {
                scrub_value(&mut call.input);
            }
            m.images.clear();
            m.provider_state = None;
            m.reasoning = None;
        }
        step.response.text = clean(&step.response.text);
        for call in &mut step.response.tool_calls {
            scrub_value(&mut call.input);
        }
        for r in &mut step.results {
            r.content = clean(&r.content);
        }
    }
    rec
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(id: &str, name: &str, input: Value) -> ToolCall {
        ToolCall { id: id.into(), name: name.into(), input }
    }

    #[test]
    fn a_status_is_read_from_the_wording_of_a_result() {
        let c = call("1", "t", json!({}));
        let of = |text: &str, err: bool| status_of(&Message::tool_result(&c, text, err));
        assert_eq!(of("fine", false), "ok");
        assert_eq!(of("shown to the owner: the page. Nothing was changed.", false), "shown");
        assert_eq!(of("partly done: 3 of 5. Missing: 2. Next: ask.", false), "partial");
        assert_eq!(of("not done: x. Next: y.", true), "notDone");
        assert_eq!(of("not executed: the user denied this action", true), "denied");
        assert_eq!(of("boom", true), "error");
    }

    #[test]
    fn the_recorder_writes_nothing_until_asked_and_the_export_redacts() {
        let dir = tempfile::tempdir().unwrap();
        let r = Recorder::new(dir.path().join("recordings"));
        assert!(r.export("s1", "t", "chat", false).is_none() && !dir.path().join("recordings").exists(), "nothing recorded, nothing on disk");
        r.turn("s1", "my own words with sk-abcdef1234567890abcdef", Via::Text);
        r.tool("s1", "read_file", true, false);
        r.step(
            "s1",
            vec!["read_file".into()],
            vec![Message::user("my own words with sk-abcdef1234567890abcdef"), Message::user("[note from the daemon]").with_via(Via::Note)],
            RecResponse { text: "token: 0123456789abcdef0123456789".into(), tool_calls: vec![call("c1", "read_file", json!({"path": "/etc/x", "key": "sk-abcdef1234567890abcdef"}))] },
        );
        r.results("s1", vec![RecResult { id: "c1".into(), name: "read_file".into(), status: "ok".into(), content: "password: hunter2hunter2".into() }]);
        r.tool("s1", "read_file", true, false);

        let withheld = r.export("s1", "a title", "chat", false).unwrap();
        assert_eq!(withheld.turns[0].text, WITHHELD);
        assert_eq!(withheld.steps[0].messages[0].content, WITHHELD, "the owner's words are withheld");
        assert_eq!(withheld.steps[0].messages[1].content, "[note from the daemon]", "a note is the daemon's, not the owner's");
        assert_eq!(withheld.tools.len(), 1, "a tool is listed once");
        let text = serde_json::to_string(&withheld).unwrap();
        assert!(!text.contains("sk-abcdef") && !text.contains("0123456789abcdef0123") && !text.contains("hunter2hunter2"), "no secret in the export: {text}");
        assert_eq!(withheld.steps[0].results[0].content, "[removed]");

        let confirmed = r.export("s1", "a title", "chat", true).unwrap();
        assert!(confirmed.turns[0].text.starts_with("my own words with [removed]"), "the owner's words are kept, secrets still go: {}", confirmed.turns[0].text);
        r.remove("s1");
        assert!(r.export("s1", "t", "chat", true).is_none());
    }

    #[test]
    fn a_recording_is_read_back_and_a_file_that_is_not_one_says_why() {
        let rec = Recording::empty();
        let text = serde_json::to_string(&rec).unwrap();
        assert_eq!(Recording::parse(&text).unwrap(), rec);
        assert!(Recording::parse("{}").unwrap_err().starts_with("not a recording"));
        assert!(Recording::parse(&text.replace("kagent-recording", "other")).unwrap_err().contains("format is \"other\""));
        assert!(Recording::parse(&text.replace("\"version\":1", "\"version\":9")).unwrap_err().contains("version 9"));
    }
}
