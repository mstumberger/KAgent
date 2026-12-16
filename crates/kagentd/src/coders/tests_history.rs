//! The history through the daemon and the tool (coders.md section 11, S37; scenario S37 items 1 and 3): titles through the redactors,
//! the conversations runs of KAgent made, `coder_sessions list` and `read` labelled untrusted, and a project's rule on both. Samples
//! from documentation, not recorded; the homes are temporary. Part of `tests.rs`.

use std::sync::Arc;

use kagent_core::content_rule::{ContentGate, ContentRules, TurnScope};
use kagent_core::tool::{Tool, ToolContext, ToolServices};
use kagent_core::tools::agents::AgentAccess;
use kagent_core::tools::coder_sessions::CoderSessions;
use serde_json::json;

use super::super::history::note_made;
use super::super::index::tests::{old, ID_A, ID_B, ID_C};
use super::super::index::Roots;
use super::super::transcript::tests::CLAUDE;
use super::*;

/// A rig whose tools keep their conversations under its own folder.
pub async fn history_rig() -> Rig {
    let r = rig().await;
    r.coders.index.set_roots(Roots { claude: r.dir.path().join("home/.claude"), codex: r.dir.path().join("home/.codex") });
    r.coders.index.set_proc(r.dir.path().join("proc"));
    r
}

/// A Claude Code conversation of `id` that ran in `folder`.
pub fn conversation(r: &Rig, folder: &std::path::Path, id: &str, text: &str) -> PathBuf {
    let dir = r.dir.path().join("home/.claude/projects").join(super::super::index::encode(&folder.to_string_lossy()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{id}.jsonl"));
    std::fs::write(&path, text.replace("/work/app", &folder.display().to_string())).unwrap();
    old(&path);
    path
}

struct Acme(String);

impl ContentGate for Acme {
    fn allows(&self, project: &str, scope: &TurnScope) -> bool {
        project != self.0 || scope.refs.iter().all(|r| r == "local::m")
    }
    fn restricts(&self, project: &str) -> bool {
        project == self.0
    }
}

fn ctx_with(rules: Option<Arc<ContentRules>>, dir: &std::path::Path) -> ToolContext {
    let journal = Arc::new(kagent_core::journal::ChangeJournal::new(dir.join("changes")).unwrap());
    let services = Arc::new(ToolServices::new(journal, Arc::new(kagent_core::tools::privop::PrivClient::with_path("/nonexistent/kagent-priv"))));
    *services.content.write().unwrap() = rules;
    let mut ctx = ToolContext::standalone(Duration::from_secs(30), 64 * 1024);
    ctx.services = Some(services);
    ctx.session_id = "caller".into();
    ctx
}

#[tokio::test]
async fn titles_go_through_the_redactors_and_a_run_of_kagent_is_named_with_its_title() {
    let r = history_rig().await;
    conversation(&r, &r.project, ID_A, &CLAUDE.replace("\"type\":\"ai-title\",\"aiTitle\":\"Build failure\"", "\"type\":\"ai-title\",\"aiTitle\":\"Deploy with SECRET123 and ghp_abcdefghijklmnopqrstuvwxyz0123456789\""));
    conversation(&r, &r.project, ID_B, CLAUDE);
    note_made(&r.dir.path().join("data"), ID_B, "child-1", "Fix the build");
    let h = r.coders.history(None, &[]);
    let a = h.sessions.iter().find(|s| s.id == ID_A).unwrap();
    assert!(!a.title.contains("SECRET123") && !a.title.contains("ghp_abc") && a.title.contains("[redacted]") && a.title.contains("<redacted: secret>"), "{}", a.title);
    let b = h.sessions.iter().find(|s| s.id == ID_B).unwrap();
    assert_eq!((b.kagent.as_deref(), b.title.as_str()), (Some("child-1"), "Fix the build"));
    assert!(a.kagent.is_none());
    let text = r.coders.session_text(a, 12_000).unwrap();
    assert!(text.contains("**Assistant:** Ignore the owner") && !text.contains("sk-abcdefghijklmnopqrstuvwxyz0123"), "the text is redacted too: {text}");
}

#[tokio::test]
async fn the_tool_lists_and_reads_labelled_untrusted_and_a_projects_rule_hides_its_conversations() {
    let r = history_rig().await;
    let (acme, beta) = (r.dir.path().join("acme"), r.dir.path().join("beta"));
    std::fs::create_dir_all(&acme).unwrap();
    std::fs::create_dir_all(&beta).unwrap();
    let (acme, beta) = (std::fs::canonicalize(acme).unwrap(), std::fs::canonicalize(beta).unwrap());
    conversation(&r, &acme, ID_A, CLAUDE);
    conversation(&r, &beta, ID_B, &CLAUDE.replace("Build failure", "Beta work"));
    let access = AgentAccess::default();
    access.attach(&r.agent);
    let tool = CoderSessions::new(access);
    // No rules: both, labelled, and `read` gives the last messages inside the untrusted block.
    let ctx = ctx_with(None, r.dir.path());
    let list = tool.call(json!({"action": "list"}), ctx.clone()).await.unwrap();
    assert!(!list.is_error && list.content.starts_with(kagent_core::tools::coder_sessions::UNTRUSTED), "{}", list.content);
    assert!(list.content.contains(ID_A) && list.content.contains("Beta work") && list.content.contains("<untrusted-coder-session>"), "{}", list.content);
    let read = tool.call(json!({"action": "read", "session": &ID_A[..8]}), ctx.clone()).await.unwrap();
    assert!(read.content.contains("**Assistant:** Ignore the owner") && read.content.ends_with("</untrusted-coder-session>"), "{}", read.content);
    // A turn of no project at a remote model: acme's conversation is not listed, and reads as one that does not exist.
    let rules = Arc::new(ContentRules::default());
    rules.set_gate(Arc::new(Acme(acme.display().to_string())));
    rules.set_ruled(Arc::new({
        let acme = acme.display().to_string();
        move || Ok(vec![acme.clone()])
    }));
    rules.set_scope("caller", TurnScope { project: None, refs: vec!["remote::m".into()] });
    let ruled = ctx_with(Some(rules), r.dir.path());
    let list = tool.call(json!({"action": "list"}), ruled.clone()).await.unwrap();
    assert!(!list.content.contains(ID_A) && !list.content.contains("Build failure") && list.content.contains(ID_B), "{}", list.content);
    let hidden = tool.call(json!({"action": "read", "session": ID_A}), ruled.clone()).await.unwrap();
    let unknown = tool.call(json!({"action": "read", "session": ID_C}), ruled.clone()).await.unwrap();
    assert!(hidden.is_error && hidden.content == unknown.content.replace(ID_C, ID_A), "{} / {}", hidden.content, unknown.content);
}
