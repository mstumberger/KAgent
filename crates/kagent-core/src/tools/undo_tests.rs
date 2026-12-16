//! `run_undo` with a handler: a refusal that touched nothing leaves the change `Applied`, so the owner's own Undo still works; a real
//! failure is saved as `UndoFailed`, and a success as `Undone`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::run_undo;
use crate::journal::{Change, ChangeJournal, ChangeStatus};
use crate::tool::{ToolContext, ToolServices, UndoHandler, UndoOutcome};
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
