//! What the runner asks of a coding tool (coders.md section 1): one adapter per tool, each a thin table of its command, how the
//! job and the permission profile are given, and how a line it prints becomes the common events of a run. The runner (process,
//! limits, transcript, records) is the same for all of them.

use std::path::PathBuf;

use kagent_core::agent::children::{CoderProfile, CoderTool};
use serde_json::Value;

/// What an adapter needs to build the command of one run.
pub struct RunSpec<'a> {
    pub profile: &'a CoderProfile,
    /// A model the call named; else the profile's; else the tool's own default.
    pub model: Option<&'a str>,
    /// The run's id: a UUID, the id of its session.
    pub run_id: &'a str,
    /// KAgent's own folders, closed to the file tools of the coder (`protect::dirs`).
    pub deny: &'a [PathBuf],
    /// A research run's MCP configuration (coders.md section 14.2): the daemon's file, never a profile's.
    pub mcp_config: Option<&'a std::path::Path>,
    /// The tool's conversation this run continues (coders.md section 7.3), a canonical UUID: the command of a new run of the profile
    /// with the resume in it, so the limits are today's and never the old session's.
    pub resume: Option<ResumeSpec<'a>>,
}

/// A resume in the command (coders.md section 7.3): the whole id, the checked folder it runs in, and whether it continues a copy.
#[derive(Debug, Clone, Copy)]
pub struct ResumeSpec<'a> {
    pub id: &'a str,
    pub folder: &'a std::path::Path,
    /// Claude Code's `--fork-session`: a conversation KAgent did not start keeps its one writer.
    pub fork: bool,
}

impl RunSpec<'_> {
    pub fn model(&self) -> Option<&str> {
        self.model.map(str::trim).filter(|m| !m.is_empty()).or_else(|| Some(self.profile.model.trim()).filter(|m| !m.is_empty()))
    }
}

/// The command of a run, after the binary: its arguments and the variables the tool needs besides the short allow list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Launch {
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// How a run ended, as the tool said it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Verdict {
    pub ok: bool,
    /// The final message (the partial text when the run failed).
    pub text: String,
    pub error: Option<String>,
    pub turns: Option<u64>,
    pub cost: Option<f64>,
    /// Tokens as the tool counts them (untrusted: `reported_count`).
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// What the tool refused to do for lack of permission ("Bash(cargo publish)").
    pub denied: Vec<String>,
    /// The tool stopped on a usage limit of the subscription: what it said.
    pub limit: Option<String>,
}

/// A line of the tool's stream, in the words of KAgent.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The tool's own conversation id.
    Session(String),
    Model(String),
    Text(String),
    Call { id: String, name: String, input: Value },
    Result { id: String, text: String, is_error: bool },
    /// One step of the tool that cost this much (when it says).
    Turn(Option<f64>),
    /// The tokens of one step of the tool, when it says.
    Tokens { input: Option<u64>, output: Option<u64> },
    /// The tool's own verdict (a stream that has one).
    Final(Verdict),
    Error(String),
    /// A line that is understood and has nothing to show (reasoning, usage, hooks).
    Ignored,
}

pub trait Adapter: Send + Sync {
    fn tool(&self) -> CoderTool;
    /// The command on `PATH` unless `coders.<tool>Binary` says another.
    fn command(&self) -> &'static str;
    fn install_link(&self) -> &'static str;
    /// The arguments of the help whose output must list `required_options`: a version that does not is "not supported".
    fn probe_args(&self) -> &'static [&'static str];
    fn required_options(&self) -> &'static [&'static str];
    /// The command of a run. The job goes on stdin, never here.
    fn launch(&self, spec: &RunSpec) -> Launch;
    /// A line of stdout: its events. `None`: the line is not one this tool's stream has (plain text).
    fn parse_line(&self, line: &str) -> Option<Vec<Event>>;
    /// The command with the fixed flags of an owner's profile added (coders.md section 3.1): after the tool's own, before the
    /// stdin marker a tool puts last.
    fn with_flags(&self, mut args: Vec<String>, extra: Vec<String>) -> Vec<String> {
        args.extend(extra);
        args
    }
    /// Whether the stream has a line that says how the run ended (Claude Code's `result`); OpenCode's does not: its last text is
    /// the answer of a run that exited 0.
    fn has_result_line(&self) -> bool {
        true
    }
    /// A tool whose output may be plain text: the verdict of a run that printed no line of the stream.
    fn plain_verdict(&self, _plain: &str) -> Option<Verdict> {
        None
    }
    /// Whether a text says the subscription's usage limit was reached: what it said.
    fn usage_limit(&self, text: &str) -> Option<String> {
        usage_limit(text)
    }
}

/// A count a tool reported. Absent is `None`. A value that is present and is not a whole non-negative number (negative, fractional, text)
/// is passed on as `u64::MAX`, which the run's totals refuse and count as refused (workflows.md section 14.3): a tool's numbers are data.
pub fn reported_count(v: Option<&Value>) -> Option<u64> {
    match v {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_u64().unwrap_or(u64::MAX)),
    }
}

/// The phrases the tools use for "you have used what the plan gives".
pub fn usage_limit(text: &str) -> Option<String> {
    // "You've hit your session limit · resets 3:45pm" (Claude Code's errors page; from documentation, not recorded).
    const PHRASES: [&str; 12] = ["usage limit", "hit your limit", "you've hit your", "you\u{2019}ve hit your", "limit \u{b7} resets", "limit reached", "rate limit", "rate_limit", "quota", "resource_exhausted", "too many requests", "credit balance is too low"];
    let lower = text.to_lowercase();
    PHRASES.iter().any(|p| lower.contains(p)).then(|| kagent_core::agent::children::cut(text.trim(), 300).replace('\n', " "))
}

/// The one line a card shows for a call: the name and its main argument.
pub fn summary(name: &str, input: &Value) -> String {
    let arg = ["command", "file_path", "filePath", "path", "notebook_path", "pattern", "url", "query", "description", "prompt"]
        .iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str))
        .unwrap_or_default();
    let arg = kagent_core::agent::children::cut(arg.trim(), 120).replace('\n', " ");
    if arg.is_empty() { name.to_string() } else { format!("{name}: {arg}") }
}

/// The file a call names, and whether it changes it (the tool names of Claude Code and OpenCode).
pub fn touched(name: &str, input: &Value) -> Option<(String, bool)> {
    let changed = match name.to_lowercase().as_str() {
        "edit" | "write" | "multiedit" | "notebookedit" | "patch" | "apply_patch" | "str_replace_editor" | "file_change" => true,
        "read" | "view" | "notebookread" => false,
        _ => return None,
    };
    let path = ["file_path", "filePath", "path", "notebook_path"].iter().find_map(|k| input.get(*k).and_then(Value::as_str))?.trim();
    (!path.is_empty()).then(|| (path.to_string(), changed))
}


/// A tool result's content as text: a string, or an array of `{type: text, text}`.
pub fn content_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().filter_map(|i| i.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// The allowlist of the `edit` profiles (coders.md section 3), as the commands a tool may run without asking: program and
/// the arguments that start the allowed call.
pub const EDIT_COMMANDS: [&str; 17] = [
    "cargo build", "cargo check", "cargo clippy", "cargo test", "go build", "go vet", "go test", "npm run build", "npm run lint", "npm test", "pnpm build", "pnpm lint", "pnpm test", "pytest", "git diff",
    "git log", "git show",
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_call_is_one_line_and_names_its_file() {
        assert_eq!(summary("Bash", &json!({"command": "cargo test\n-q"})), "Bash: cargo test -q");
        assert_eq!(summary("TodoWrite", &json!({"todos": []})), "TodoWrite");
        assert_eq!(touched("Edit", &json!({"file_path": "/p/a.rs"})), Some(("/p/a.rs".into(), true)));
        assert_eq!(touched("read", &json!({"filePath": "/p/b.rs"})), Some(("/p/b.rs".into(), false)));
        assert_eq!(touched("Bash", &json!({"command": "rm /p/c"})), None);
    }

    #[test]
    fn usage_limits_are_recognised_by_their_words() {
        assert!(usage_limit("Claude AI usage limit reached|1764500000").is_some());
        assert!(usage_limit("You've hit your limit - resets 3pm").is_some());
        assert!(usage_limit("everything compiled").is_none());
        assert_eq!(usage_limit("You've hit your session limit · resets 3:45pm").as_deref(), Some("You've hit your session limit · resets 3:45pm"), "the words keep the reset time");
    }
}

#[cfg(test)]
pub mod fake {
    //! A fake adapter for the tests of the runner and the probe: its stream is JSON lines `{"k": "text", "v": ...}`; its help
    //! must print `options`. It stands for any tool, and no real tool is ever started by a test.
    use serde_json::{json, Value};

    use super::*;

    pub struct Fake {
        pub tool: CoderTool,
        pub options: &'static [&'static str],
        pub result_line: bool,
    }

    impl Fake {
        pub fn claude() -> Self {
            Self { tool: CoderTool::Claude, options: &["--fake-option"], result_line: true }
        }
    }

    impl Adapter for Fake {
        fn tool(&self) -> CoderTool {
            self.tool
        }
        fn command(&self) -> &'static str {
            "fake-coder"
        }
        fn install_link(&self) -> &'static str {
            "https://example.invalid/install"
        }
        fn probe_args(&self) -> &'static [&'static str] {
            &["--help"]
        }
        fn required_options(&self) -> &'static [&'static str] {
            self.options
        }
        fn has_result_line(&self) -> bool {
            self.result_line
        }
        fn launch(&self, spec: &RunSpec) -> Launch {
            let mut args: Vec<String> = vec!["run".into(), spec.run_id.into(), spec.profile.mode.id().into(), spec.model().unwrap_or("-").into()];
            if let Some(r) = spec.resume {
                args.extend(["resume".into(), r.id.into()]);
            }
            Launch { args, env: vec![("FAKE_EXTRA".into(), "1".into())] }
        }
        fn parse_line(&self, line: &str) -> Option<Vec<Event>> {
            let v: Value = serde_json::from_str(line.trim()).ok()?;
            let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
            Some(vec![match v.get("k").and_then(Value::as_str)? {
                "session" => Event::Session(text("v")),
                "model" => Event::Model(text("v")),
                "text" => Event::Text(text("v")),
                "call" => Event::Call { id: text("id"), name: text("name"), input: v.get("input").cloned().unwrap_or(json!({})) },
                "result" => Event::Result { id: text("id"), text: text("text"), is_error: v.get("err").and_then(Value::as_bool).unwrap_or(false) },
                "turn" => Event::Turn(v.get("cost").and_then(Value::as_f64)),
                "tokens" => Event::Tokens { input: reported_count(v.get("input")), output: reported_count(v.get("output")) },
                "error" => Event::Error(text("v")),
                "final" => Event::Final(Verdict {
                    ok: v.get("ok").and_then(Value::as_bool).unwrap_or(false),
                    text: text("text"),
                    error: v.get("error").and_then(Value::as_str).map(str::to_string),
                    turns: v.get("turns").and_then(Value::as_u64),
                    cost: v.get("cost").and_then(Value::as_f64),
                    input_tokens: reported_count(v.get("input_tokens")),
                    output_tokens: reported_count(v.get("output_tokens")),
                    denied: v.get("denied").and_then(Value::as_array).map(|d| d.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
                    limit: v.get("limit").and_then(Value::as_str).map(str::to_string),
                }),
                _ => Event::Ignored,
            }])
        }
        fn plain_verdict(&self, plain: &str) -> Option<Verdict> {
            let text = plain.trim();
            (!text.is_empty() && self.tool == CoderTool::Agy).then(|| Verdict { ok: true, text: text.to_string(), ..Default::default() })
        }
    }
}
