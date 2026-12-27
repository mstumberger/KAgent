//! `run_undo` with a handler: a refusal that touched nothing leaves the change `Applied`, so the owner's own Undo still works; a real
//! failure is saved as `UndoFailed`, and a success as `Undone`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{run_undo, UndoChange};
use crate::journal::{Change, ChangeJournal, ChangeStatus};
use crate::tool::{Tool, ToolContext, ToolServices, UndoHandler, UndoOutcome};
use crate::tools::privop::PrivClient;

/// Answers each call with the next outcome of its list, and counts the calls.
struct Scripted(Mutex<Vec<UndoOutcome>>);

#[async_trait]
impl UndoHandler for Scripted {
    fn action(&self) -> &'static str {
        "scripted"
    }
    async fn undo(&self, _undo: &Value) -> (bool, String) {
        (false, "not used".into())
    }
    async fn undo_from(&self, _undo: &Value, _ctx: &ToolContext) -> UndoOutcome {
        self.0.lock().unwrap().remove(0)
    }
}

fn world(outcomes: Vec<UndoOutcome>) -> (tempfile::TempDir, Arc<ChangeJournal>, ToolContext) {
    let dir = tempfile::tempdir().unwrap();
    let journal = Arc::new(ChangeJournal::new(dir.path().join("changes")).unwrap());
    let services = Arc::new(ToolServices::new(journal.clone(), Arc::new(PrivClient::with_path("/nonexistent/kagent-priv"))));
    services.undo.write().unwrap().push(Arc::new(Scripted(Mutex::new(outcomes))));
    let mut ctx = ToolContext::standalone(Duration::from_secs(30), 64 * 1024);
    ctx.services = Some(services);
    (dir, journal, ctx)
}

fn applied(journal: &ChangeJournal) -> String {
    let id = ChangeJournal::new_id();
    let change = Change {
        id: id.clone(),
        ts: chrono::Utc::now(),
        session_id: "s".into(),
        call_id: "c".into(),
        tool: "test".into(),
        summary: "a change".into(),
        op: json!({"kind": "user"}),
        undo: Some(json!({"kind": "user", "action": "scripted"})),
        privileged: false,
        status: ChangeStatus::Applied,
        before: None,
        after: None,
        undone_at: None,
        note: None,
    };
    journal.save(&change).unwrap();
    id
}

#[tokio::test]
async fn a_refused_undo_leaves_the_change_applied_and_a_later_undo_still_runs() {
    let (_dir, journal, ctx) = world(vec![UndoOutcome::Refused("only the owner".into()), UndoOutcome::Done("removed".into())]);
    let id = applied(&journal);
    let out = run_undo(&ctx, &id).await.unwrap();
    assert!(out.is_error && out.content.contains("refused") && out.content.contains("only the owner"), "{}", out.content);
    let c = journal.get(&id).unwrap();
    assert_eq!((c.status, c.undone_at, c.note), (ChangeStatus::Applied, None, None), "nothing was touched, so nothing is saved");
    let out = run_undo(&ctx, &id).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(journal.get(&id).unwrap().status, ChangeStatus::Undone);
}

#[tokio::test]
async fn a_real_failure_is_still_saved_as_undo_failed() {
    let (_dir, journal, ctx) = world(vec![UndoOutcome::Failed("the router answered 500".into())]);
    let id = applied(&journal);
    let out = run_undo(&ctx, &id).await.unwrap();
    assert!(out.is_error && out.content.contains("FAILED"), "{}", out.content);
    let c = journal.get(&id).unwrap();
    assert_eq!(c.status, ChangeStatus::UndoFailed);
    assert_eq!(c.note.as_deref(), Some("the router answered 500"));
}

/// Project acme allows only `local::m`; every other project has no rule.
struct Acme;
impl crate::content_rule::ContentGate for Acme {
    fn allows(&self, project: &str, scope: &crate::content_rule::TurnScope) -> bool {
        project != "/w/acme" || (!scope.refs.is_empty() && scope.refs.iter().all(|r| r == "local::m"))
    }
    fn restricts(&self, project: &str) -> bool {
        project == "/w/acme"
    }
}

/// A change made in `session` with this summary.
fn made_in(journal: &ChangeJournal, session: &str, summary: &str) -> String {
    let id = applied(journal);
    let mut c = journal.get(&id).unwrap();
    c.session_id = session.into();
    c.summary = summary.into();
    journal.save(&c).unwrap();
    id
}

/// The world with the rules installed: session `a` is acme's, `b` has no project, `kid` is a subagent of `a`.
fn ruled(dir: &std::path::Path, ctx: &mut ToolContext, caller: &str, project: Option<&str>, refs: &[&str]) -> Arc<crate::content_rule::ContentRules> {
    let sessions = dir.join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(sessions.join("a.meta.json"), r#"{"id":"a","project":"/w/acme"}"#).unwrap();
    std::fs::write(sessions.join("b.meta.json"), r#"{"id":"b"}"#).unwrap();
    std::fs::write(sessions.join("kid.meta.json"), r#"{"id":"kid","parent":"a"}"#).unwrap();
    let rules = Arc::new(crate::content_rule::ContentRules::default());
    rules.set_gate(Arc::new(Acme));
    rules.set_sessions(sessions);
    rules.set_ruled(Arc::new(|| Ok(vec!["/w/acme".to_string()])));
    rules.set_scope(caller, crate::content_rule::TurnScope { project: project.map(String::from), refs: refs.iter().map(|r| r.to_string()).collect() });
    *ctx.services.as_ref().unwrap().content.write().unwrap() = Some(rules.clone());
    ctx.session_id = caller.into();
    rules
}

#[tokio::test]
async fn list_changes_and_undo_withhold_a_ruled_projects_changes() {
    use crate::tool::Tool;
    let (dir, journal, mut ctx) = world(vec![]);
    let secret = made_in(&journal, "a", "edited /w/acme/secret-plan.md");
    let by_kid = made_in(&journal, "kid", "edited /w/acme/kid-notes.md");
    made_in(&journal, "b", "edited /w/beta/readme.md");
    made_in(&journal, "", "the owner's own change");
    // Before the rules (no content rules installed): every summary, no line.
    let all = super::ListChanges::new().call(json!({}), ctx.clone()).await.unwrap().content;
    assert!(all.contains("secret-plan") && all.contains("kid-notes") && !all.contains(super::WITHHELD), "{all}");
    // A turn of no project at a remote model: acme's summaries (and its subagent's) are gone, one line says something is.
    ruled(dir.path(), &mut ctx, "c", None, &["remote::m"]);
    let out = super::ListChanges::new().call(json!({}), ctx.clone()).await.unwrap().content;
    assert!(!out.contains("secret-plan") && !out.contains("kid-notes") && !out.contains(&secret) && !out.contains(&by_kid), "{out}");
    assert!(out.contains("beta/readme.md") && out.contains("the owner's own change") && out.ends_with(super::WITHHELD), "{out}");
    // Undo of a withheld id is the same error as an id that does not exist.
    let missing = run_undo(&ctx, "chg_doesnotexist").await.unwrap_err().to_string();
    let withheld = run_undo(&ctx, &secret).await.unwrap_err().to_string();
    assert_eq!(withheld, missing);
    assert_eq!(journal.get(&secret).unwrap().status, ChangeStatus::Applied, "nothing was undone");
    // A turn the rule allows, and acme's own conversation, see everything.
    ruled(dir.path(), &mut ctx, "c", None, &["local::m"]);
    let ok = super::ListChanges::new().call(json!({}), ctx.clone()).await.unwrap().content;
    assert!(ok.contains("secret-plan") && !ok.contains(super::WITHHELD), "{ok}");
    ruled(dir.path(), &mut ctx, "a", Some("/w/acme"), &["remote::m"]);
    let own = super::ListChanges::new().call(json!({}), ctx.clone()).await.unwrap().content;
    assert!(own.contains("secret-plan") && own.contains("kid-notes"), "{own}");
}

/// `what_changed` lists KAgent's own changes too: the same filter and the same line as `list_changes` (routes.md section 12.12.6).
#[tokio::test]
async fn what_changed_withholds_a_ruled_projects_changes_like_list_changes() {
    use crate::tool::Tool;
    let (dir, journal, mut ctx) = world(vec![]);
    made_in(&journal, "a", "edited /w/acme/secret-plan.md");
    made_in(&journal, "b", "edited /w/beta/readme.md");
    let before = crate::tools::timeline::WhatChanged::new().call(json!({"hours": 1}), ctx.clone()).await.unwrap().content;
    assert!(before.contains("secret-plan") && !before.contains(super::WITHHELD), "{before}");
    ruled(dir.path(), &mut ctx, "c", None, &["remote::m"]);
    let out = crate::tools::timeline::WhatChanged::new().call(json!({"hours": 1}), ctx.clone()).await.unwrap().content;
    assert!(!out.contains("secret-plan") && out.contains("beta/readme.md") && out.contains(super::WITHHELD), "{out}");
}

struct Guard;

#[async_trait]
impl UndoHandler for Guard {
    fn action(&self) -> &'static str {
        "guard"
    }
    fn widens(&self) -> bool {
        true
    }
    async fn undo(&self, _undo: &Value) -> (bool, String) {
        (true, String::new())
    }
}

/// remote.md section 9.2: what the undo does decides whether a phone signs it, and what nobody looked up is signed.
#[tokio::test]
async fn the_undo_of_a_root_change_of_a_guard_or_of_a_skill_widens() {
    let (_dir, journal, ctx) = world(Vec::new());
    ctx.services().unwrap().undo.write().unwrap().push(Arc::new(Guard));
    let tool = UndoChange::new();
    let config = crate::agent::hooks::protect::dirs().0;
    for (undo, signed) in [
        (json!({"op": "sysctl_set", "key": "vm.swappiness", "value": "60"}), true),
        (json!({"kind": "user", "action": "guard"}), true),
        (json!({"kind": "user", "action": "restore_file", "path": config.join("skills/a/SKILL.md")}), true),
        (json!({"kind": "user", "action": "restore_moved", "from": "/tmp/t", "to": config.join("agents/a.md")}), true),
        (json!({"kind": "user", "action": "restore_file", "path": "/tmp/notes.md"}), false),
        (json!({"kind": "user", "action": "scripted"}), false),
        (json!({"kind": "user", "action": "command", "argv": ["true"]}), false),
    ] {
        let id = applied(&journal);
        let mut change = journal.get(&id).unwrap();
        change.undo = Some(undo.clone());
        journal.save(&change).unwrap();
        let input = json!({"change_id": id});
        assert!(tool.assess(&input).widens, "not looked up yet");
        tool.prime_with(&input, &ctx).await;
        assert_eq!(tool.assess(&input).widens, signed, "{undo}");
    }
}
