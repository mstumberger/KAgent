//! `sessions` tool (docs/specs/tools.md section 15): the conversation history KAgent
//! keeps (chat and voice, with tool calls): list, read one as a transcript, or export
//! it to a Markdown file the user can share (every file starts with a head: date, session, origin, model, version). `archive` and `move` change another conversation of the owner (`sessions_edit.rs`).

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::agent::hooks::protect;
use crate::protocol::{Message, Role};
use crate::secrets::scrub;
use crate::session::{SessionMeta, SessionStore};
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

pub use super::sessions_edit::SessionsAccess;

pub struct Sessions {
    contract: ToolContract,
    store: SessionStore,
    access: SessionsAccess,
    /// The owner's home: exports go inside it (a test puts a temporary folder here).
    home: std::path::PathBuf,
    /// What a turn may receive of a project (routes.md section 12.11); the daemon always attaches it.
    rules: Option<std::sync::Arc<crate::content_rule::ContentRules>>,
}

impl Sessions {
    pub fn new(dir: std::path::PathBuf) -> anyhow::Result<Self> {
        let mut contract = ToolContract::read_only(
            "sessions",
            "KAgent's saved conversations (chat and voice, including tool calls). list: recent sessions; read: one session as a transcript (session id, or omit for the current one); export: write it as Markdown to ~/Documents/KAgent/<date>-<title>.md (or `path` under your home) and return the path; archive: put another conversation of the owner away (`session` is required); move: set its folder (`session` and `path`, a folder or empty for none). Neither touches a conversation that is running or one that is not the owner's own, and there is no delete.",
            json!({"type":"object","required":["action"],"properties":{
                "action":{"type":"string","enum":["list","read","export","archive","move"]},
                "session":{"type":"string"},
                "path":{"type":"string"}
            }}),
        )
        .mutating(SideEffect::Workspace, Risk::Low);
        contract.needs_approval = false; // export writes a new file in the user's documents; archive and move are reversible changes of the owner's own list (tools.md section 15)
        Ok(Self { contract, store: SessionStore::new(dir)?, access: SessionsAccess::default(), home: super::xdg::home(), rules: None })
    }

    /// The tool that can archive and move: `access` is attached to the agent once it exists.
    pub fn with_access(mut self, access: SessionsAccess) -> Self {
        self.access = access;
        self
    }

    /// The tool under the project rules: a conversation of a project whose rule does not allow the calling turn's models is not
    /// listed, read, exported, archived or moved (routes.md section 12.11).
    pub fn with_rules(mut self, rules: std::sync::Arc<crate::content_rule::ContentRules>) -> Self {
        self.rules = Some(rules);
        self
    }

    /// The conversations the turn of `session_id` may receive. Every action looks up its id among these only, so a conversation
    /// left out answers exactly as one that does not exist (the same branch, the same words).
    fn visible(&self, metas: Vec<SessionMeta>, session_id: &str) -> Vec<SessionMeta> {
        let Some(rules) = &self.rules else { return metas };
        let scope = rules.scope_for_call(session_id);
        metas.into_iter().filter(|m| rules.may_receive(scope.as_ref(), m.project.as_deref())).collect()
    }
}

/// The head of an export and of a read: a front matter block with the date, the session, its origin, the model
/// and KAgent's version (docs/specs/tools.md, `sessions`). Values are JSON strings, which are valid YAML.
pub fn head(meta: &SessionMeta) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let origin = serde_json::to_value(meta.origin).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    let model = meta.model.as_deref().unwrap_or("default chat model");
    let model = match meta.reasoning_level.as_deref() {
        Some(level) => format!("{model} (effort {level})"),
        None => model.to_string(),
    };
    format!(
        "---\ndate: {}\nupdated: {}\nsession: {}\ntitle: {}\norigin: {}\nmodel: {}\nexported_by: KAgent {}\n---\n\n",
        meta.created_at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M"),
        meta.updated_at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M"),
        q(&meta.id),
        q(&meta.title),
        origin,
        q(&model),
        env!("CARGO_PKG_VERSION"),
    )
}

/// What `read` and `export` give: the head, then the transcript.
pub fn document(meta: &SessionMeta, msgs: &[Message]) -> String {
    format!("{}{}", head(meta), transcript(&meta.title, msgs))
}

/// The conversation as an export writes it: its secrets replaced in every field, before a transcript line cuts it, so that no
/// part of a secret stays behind. The title is also the file's name.
fn without_secrets(meta: &SessionMeta, msgs: &[Message]) -> (SessionMeta, Vec<Message>) {
    let mut meta = meta.clone();
    meta.title = scrub(&meta.title);
    meta.model = meta.model.as_deref().map(scrub);
    let mut msgs = msgs.to_vec();
    for m in &mut msgs {
        m.content = scrub(&m.content);
        m.tool_calls.iter_mut().for_each(|c| crate::recording::scrub_value(&mut c.input));
    }
    (meta, msgs)
}

/// Markdown transcript: who said what (and via voice), tool calls with a short result.
pub fn transcript(title: &str, msgs: &[Message]) -> String {
    let mut out = format!("# {title}\n\n");
    for m in msgs {
        let via = if m.via == crate::protocol::Via::Voice { " (voice)" } else { "" };
        match m.role {
            Role::User if m.via == crate::protocol::Via::Note => out.push_str(&format!("*Note of the daemon:* {}\n\n", m.content.trim())),
            Role::User => out.push_str(&format!("**You{via}:** {}\n\n", m.content.trim())),
            Role::Assistant => {
                if !m.content.trim().is_empty() {
                    out.push_str(&format!("**KAgent{via}:** {}\n\n", plain_widgets(&m.content)));
                }
                for c in &m.tool_calls {
                    out.push_str(&format!("- tool `{}` {}\n", c.name, crate::util::truncate_str(&c.input.to_string(), 200)));
                }
            }
            Role::Tool => {
                let first = m.content.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
                out.push_str(&format!("  - {} {}\n\n", if m.is_error { "failed:" } else { "->" }, crate::util::truncate_str(first, 160)));
            }
        }
    }
    out
}

/// The transcript without the panels: a line that is only a widget or diagram marker
/// (`::widget{id="<session>/<n>"}`, widgets.md section 2, diagrams.md section 3) becomes
/// `[widget <n>]` or `[diagram <n>]`. Any other line stays as it is.
pub fn plain_widgets(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let line_trimmed = line.trim();
            ["widget", "diagram"]
                .iter()
                .find_map(|kind| panel_number(line_trimmed, kind).map(|n| format!("[{kind} {n}]")))
                .unwrap_or_else(|| line.to_string())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The number in the marker line `line`, when it is a `kind` marker: as the tool answers
/// it (`::<kind>{id="<session>/<n>"}`), or the same braces as a JSON object.
fn panel_number(line: &str, kind: &str) -> Option<String> {
    let inner = line.strip_prefix("::")?.strip_prefix(kind)?.strip_prefix('{')?.strip_suffix('}')?.trim();
    let id = match serde_json::from_str::<Value>(&format!("{{{inner}}}")) {
        Ok(object) => object.get("id")?.as_str()?.to_string(),
        Err(_) => {
            let id = inner.strip_prefix("id")?.trim_start().strip_prefix('=')?.trim_start();
            id.strip_prefix('"')?.strip_suffix('"')?.to_string()
        }
    };
    let (_, n) = id.rsplit_once('/')?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| n.to_string())
}

fn safe_title(t: &str) -> String {
    let s: String = t.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let s = s.trim_matches('-').chars().take(60).collect::<String>();
    if s.is_empty() { "session".into() } else { s }
}

#[async_trait]
impl Tool for Sessions {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let action = input.get("action").and_then(Value::as_str).unwrap_or("");
        let a = CallAssessment::from_contract(&self.contract, format!("sessions {action}"), format!("sessions {action}"));
        match action {
            // The export writes a file, as `write_file` does: not into KAgent's own folders without the phone's signature.
            "export" if input.get("path").and_then(Value::as_str).is_some_and(|p| protect::is_protected(p) || protect::instructions::is_skill(p)) => a.widening(),
            "export" | "archive" => a,
            // The folder decides what a conversation is told and may touch: `PUT /api/sessions/:id/project` (remote.md section 9.2).
            "move" => a.widening(),
            _ => a.as_read_only(),
        }
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let action = input.get("action").and_then(Value::as_str).unwrap_or("");
        let metas = self.visible(self.store.list().await?, &ctx.session_id);
        if action == "list" {
            let rows = metas.iter().take(30).map(|m| format!("{}  {}  {} messages  \"{}\"", m.id, m.updated_at.format("%Y-%m-%d %H:%M"), m.message_count, m.title)).collect::<Vec<_>>().join("\n");
            return Ok(ToolOutput::ok(format!("{rows}\n{}", crate::util::more_note(metas.len(), 30, "session_search finds an older conversation by its words")).trim_end().to_string()));
        }
        if matches!(action, "archive" | "move") {
            return super::sessions_edit::change(&self.access, action, &input, &metas).await;
        }
        let wanted = input.get("session").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| ctx.session_id.clone());
        let Some(meta) = metas.iter().find(|m| m.id == wanted || m.id.starts_with(&wanted)) else {
            return Ok(ToolOutput::error(format!("no session {wanted} (see sessions list)")));
        };
        let msgs = self.store.load_messages(&meta.id).await?;
        match action {
            "read" => Ok(ToolOutput::ok(crate::util::cut_with_note(&document(meta, &msgs), 20_000, "export the session to read all of it"))),
            "export" => {
                let (meta, msgs) = without_secrets(meta, &msgs);
                let text = document(&meta, &msgs);
                let home = self.home.clone();
                let path = match input.get("path").and_then(Value::as_str).filter(|p| !p.is_empty()) {
                    Some(p) => super::xdg::expand(p),
                    None => home.join("Documents/KAgent").join(format!("{}-{}.md", meta.updated_at.format("%Y-%m-%d"), safe_title(&meta.title))),
                };
                if !path.starts_with(&home) || path.components().any(|c| c == std::path::Component::ParentDir) {
                    return Ok(ToolOutput::error("export path must be inside your home folder"));
                }
                // Judged as write_file judges it (tools.md section 4): no folder made, nothing written, through a link out of the home.
                use super::change::home;
                if let Some(dir) = path.parent() {
                    if !home::existing_inside(&home, dir) {
                        return Ok(ToolOutput::error("export path must be inside your home folder"));
                    }
                    tokio::fs::create_dir_all(dir).await?;
                }
                let real = match home::target(&home, &path.to_string_lossy()) {
                    Ok(p) => p,
                    Err(home::Refused::Link(why)) => return Ok(ToolOutput::error(why)),
                    Err(home::Refused::Outside) => return Ok(ToolOutput::error("export path must be inside your home folder")),
                };
                if let Err(why) = home::write_async(real.clone(), text, false).await {
                    return Ok(ToolOutput::error(format!("not exported: {why}")));
                }
                Ok(ToolOutput::ok(format!("exported to {}", real.display())))
            }
            _ => Ok(ToolOutput::error("action must be list, read, export, archive or move")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{ToolCall, Via};

    #[test]
    fn markdown_transcript() {
        let call = ToolCall { id: "c1".into(), name: "doctor".into(), input: json!({}) };
        let msgs = vec![
            Message::user("what is using swap?").with_via(Via::Voice),
            Message::assistant("", vec![call.clone()]),
            Message::tool_result(&call, "health score: 85/100\n...", false),
            Message::assistant("IntelliJ and PyCharm.", vec![]).with_via(Via::Voice),
        ];
        let t = transcript("Voice session", &msgs);
        assert!(t.starts_with("# Voice session"));
        assert!(t.contains("**You (voice):** what is using swap?"), "{t}");
        assert!(t.contains("- tool `doctor` {}") && t.contains("-> health score: 85/100"));
        assert!(t.contains("**KAgent (voice):** IntelliJ and PyCharm."));
        assert_eq!(safe_title("Voice session: swap?"), "Voice-session--swap");
    }

    fn meta(origin: crate::session::SessionOrigin, model: Option<&str>) -> SessionMeta {
        let mut m: SessionMeta = serde_json::from_value(json!({"id": "0f1e2d3c-aaaa-4bbb-8ccc-1234567890ab", "title": "Fan \"noise\"", "createdAt": "2026-03-05T10:30:00Z", "updatedAt": "2026-03-05T10:30:00Z"})).unwrap();
        m.origin = origin;
        m.model = model.map(String::from);
        m
    }

    /// docs/specs/tools.md, `sessions`: every export and read starts with a head.
    #[test]
    fn a_document_starts_with_its_head_and_keeps_what_it_held() {
        let call = ToolCall { id: "c1".into(), name: "terminal".into(), input: json!({"action": "list"}) };
        let msgs = vec![
            Message::user("is the fan loud?").with_via(Via::Voice),
            Message::assistant("", vec![call.clone()]),
            Message::tool_result(&call, "no terminal is open", true),
            Message::assistant("I could not list the terminals.", vec![]).with_via(Via::Voice),
        ];
        let d = document(&meta(crate::session::SessionOrigin::Voice, Some("gemini::flash")), &msgs);
        let (head, body) = d.split_once("\n---\n\n").expect("a closed front matter block");
        assert!(head.starts_with("---\ndate: 2026-03-0"), "{head}");
        for line in ["session: \"0f1e2d3c-aaaa-4bbb-8ccc-1234567890ab\"", "title: \"Fan \\\"noise\\\"\"", "origin: voice", "model: \"gemini::flash\"", &format!("exported_by: KAgent {}", env!("CARGO_PKG_VERSION"))] {
            assert!(head.contains(line), "{line} in {head}");
        }
        assert!(body.starts_with("# Fan \"noise\"\n"), "{body}");
        // Tool lines and failures appear (the review of the export folder, check C7).
        assert!(body.contains("- tool `terminal` {\"action\":\"list\"}") && body.contains("  - failed: no terminal is open"), "{body}");
        assert!(body.contains("**You (voice):** is the fan loud?"), "{body}");
    }

    #[test]
    fn the_head_names_the_default_model_and_every_origin() {
        use crate::session::SessionOrigin as O;
        let h = head(&meta(O::Chat, None));
        assert!(h.contains("origin: chat") && h.contains("model: \"default chat model\""), "{h}");
        let mut m = meta(O::Telegram, Some("p::m"));
        m.reasoning_level = Some("high".into());
        let h = head(&m);
        assert!(h.contains("origin: telegram") && h.contains("model: \"p::m (effort high)\""), "{h}");
    }

    /// Scenario S33 item 1: an export replaces the markers, and so does `sessions read`.
    #[test]
    fn the_transcript_replaces_the_widget_markers() {
        let marker = "::widget{id=\"0f1e2d3c-aaaa-4bbb-8ccc-1234567890ab/7\"}";
        let answer = format!("Your doctor score:\n\n{marker}\n\n::widget{{ \"id\": \"s/12\" }}\n  ::widget{{id=\"s/3\"}}  \nstill text: {marker}\n::widget{{id=\"no-number\"}}\n::todo{{id=\"s/1\"}}");
        let back = plain_widgets(&answer);
        assert_eq!(back.lines().filter(|l| l.starts_with("[widget")).collect::<Vec<_>>(), ["[widget 7]", "[widget 12]", "[widget 3]"]);
        assert!(back.contains(&format!("still text: {marker}")), "only a line that is the marker: {back}");
        assert!(back.contains("::widget{id=\"no-number\"}") && back.contains("::todo{id=\"s/1\"}"), "{back}");
        let msgs = vec![Message::user("how is my machine?"), Message::assistant(answer, vec![])];
        let t = transcript("gauge", &msgs);
        assert!(t.contains("[widget 7]\n\n"), "{t}");
        assert_eq!(t.matches("[widget ").count(), 3, "the three lines that are the marker: {t}");

        // A diagram's marker the same way (diagrams.md section 3).
        let diagram = format!("Who calls whom:\n::diagram{{id=\"{}/2\"}}\n::diagram{{id=\"no-number\"}}\n::diagramx{{id=\"s/1\"}}", "0f1e");
        assert_eq!(plain_widgets(&diagram), "Who calls whom:\n[diagram 2]\n::diagram{id=\"no-number\"}\n::diagramx{id=\"s/1\"}");
        assert!(t.contains(&format!("still text: {marker}")), "a marker inside a line of text is text: {t}");
    }

    /// docs/specs/tools.md, `sessions`: an export has its secrets removed, also from the file name, and a secret that lies
    /// across the cut of a tool line leaves no part behind.
    #[tokio::test]
    async fn an_exported_file_holds_no_secret() {
        // Made up; `ZqZq` stands in all three, so that a part of one is found too.
        let key = "sk-ZqZqmadeup0000madeup";
        let run = "ZqZqMadeUp0123456789ZqZqMadeUp0123456789";
        let home = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut tool = Sessions::new(dir.path().to_path_buf()).unwrap();
        tool.home = home.path().to_path_buf();
        let store = crate::session::SessionStore::new(dir.path()).unwrap();
        let id = store.create(&format!("router {key}")).await.unwrap().id;
        // The long run starts a few characters before the cut of the input (200) and of the result (160).
        let call = ToolCall { id: "c1".into(), name: "terminal".into(), input: json!({"command": format!("{} {run}", "a ".repeat(90))}) };
        let msgs = [
            Message::user(format!("my password: ZqZqhunter2hunter2 and {key}")),
            Message::assistant("", vec![call.clone()]),
            Message::tool_result(&call, format!("{} {run}", "b ".repeat(72)), false),
            Message::assistant(format!("The key is {run}, the file is /etc/fstab."), vec![]),
        ];
        store.append(&id, &msgs).await.unwrap();
        let ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 100_000);
        for path in [None, Some(home.path().join("out.md"))] {
            let out = tool.call(json!({"action": "export", "session": id, "path": path}), ctx.clone()).await.unwrap();
            assert!(!out.is_error, "{}", out.content);
            let file = std::path::PathBuf::from(out.content.strip_prefix("exported to ").expect("the path"));
            let text = std::fs::read_to_string(&file).unwrap();
            assert!(!text.contains("ZqZq"), "a secret is in the file: {text}");
            assert!(!out.content.contains("ZqZq"), "a secret is in the file name: {}", out.content);
            assert!(text.contains(crate::secrets::REMOVED) && text.contains("the file is /etc/fstab."), "{text}");
        }
    }

    /// agent-loop.md B.2 question 4: a cut list or transcript says so and how to get the rest.
    #[tokio::test]
    async fn a_long_list_and_a_long_transcript_say_what_was_cut() {
        let dir = tempfile::tempdir().unwrap();
        let tool = Sessions::new(dir.path().to_path_buf()).unwrap();
        let store = crate::session::SessionStore::new(dir.path()).unwrap();
        let mut last = String::new();
        for i in 0..32 {
            last = store.create(&format!("s{i}")).await.unwrap().id;
        }
        let ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 100_000);
        let list = tool.call(json!({"action": "list"}), ctx.clone()).await.unwrap();
        assert!(list.content.ends_with("... 2 more not shown (session_search finds an older conversation by its words)"), "{}", list.content);
        store.append(&last, &[Message::user("x".repeat(25_000))]).await.unwrap();
        let read = tool.call(json!({"action": "read", "session": last}), ctx).await.unwrap();
        assert!(read.content.contains("\n[cut: ") && read.content.ends_with("(export the session to read all of it)]"), "{}", &read.content[read.content.len() - 120..]);
    }
}
