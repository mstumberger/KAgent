//! The lock, the start-up recovery, a panic in the work and what Continue may do (local-models.md sections 13D.3 and 13D.4).

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};

use super::apply::Host;
use super::http::test_click;
use super::journal;
use super::run::State;
use super::tests_apply::{apply_rig, run_through, setting, ARig, TestHost};
use super::undo::UndoReq;
use super::super::pull::Refusal;
use super::super::tests_router::wait_for;

/// A host whose settings write panics (a bug in the work), or is refused.
struct BadHost {
    inner: Arc<TestHost>,
    panic: bool,
}

#[async_trait::async_trait]
impl Host for BadHost {
    async fn write_settings(&self, _patch: Value) -> Result<(), String> {
        assert!(!self.panic, "a bug in the work");
        Err("refused for the test".into())
    }

    fn settings_file(&self) -> PathBuf {
        self.inner.settings_file()
    }

    fn providers_file(&self) -> PathBuf {
        self.inner.providers_file()
    }
}

async fn idle(a: &ARig) {
    wait_for("the work to end", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
}

#[tokio::test]
async fn a_panic_in_an_apply_clears_the_active_run_and_the_next_attempt_is_not_refused() {
    let a = apply_rig().await;
    let p = a.r.lm.migrate_preview(None).await;
    let host = Arc::new(BadHost { inner: a.host.clone(), panic: true });
    let id = a.r.lm.migrate_apply(test_click(), host, super::apply::ApplyReq { plan_id: p.plan_id, copy: false, folder: None }).await.unwrap();
    idle(&a).await;
    let run = a.r.lm.run_view(&id).unwrap();
    assert_eq!(run.state, State::Failed, "{run:?}");
    assert!(run.error.as_deref().unwrap().contains("stopped unexpectedly"), "{:?}", run.error);
    assert!(!journal::root(&a.r.lm.dirs.data).join(journal::LOCK).exists(), "the lock is let go");
    // Not 409 "a migration is running": Continue works with a host that does not panic.
    a.r.lm.migrate_continue(test_click(), a.host.clone(), &id).await.unwrap();
    idle(&a).await;
    assert_eq!(a.r.lm.run_view(&id).unwrap().state, State::Done);
}

#[tokio::test]
async fn a_panic_in_an_undo_clears_the_active_run_too() {
    let a = apply_rig().await;
    let run = run_through(&a, false).await;
    let host = Arc::new(BadHost { inner: a.host.clone(), panic: true });
    a.r.lm.migrate_undo(test_click(), host, &run.id, UndoReq::default()).await.unwrap();
    idle(&a).await;
    let after = a.r.lm.run_view(&run.id).unwrap();
    assert_eq!((after.state, after.attempt.as_str()), (State::Failed, "undo"), "{after:?}");
    a.r.lm.migrate_undo(test_click(), a.host.clone(), &run.id, UndoReq::default()).await.unwrap();
    idle(&a).await;
    assert_eq!(a.r.lm.run_view(&run.id).unwrap().state, State::Undone);
}

/// A killed apply: no `end` line, the lock left behind (this process's own pid, as the tests' stand-in for a dead daemon).
async fn killed(a: &ARig) -> String {
    *a.r.lm.migrations.cfg.kill_after.lock().unwrap() = Some("files");
    let p = a.r.lm.migrate_preview(None).await;
    let id = a.r.lm.migrate_apply(test_click(), a.host.clone(), super::apply::ApplyReq { plan_id: p.plan_id, copy: false, folder: None }).await.unwrap();
    idle(a).await;
    id
}

#[tokio::test]
async fn a_run_whose_lock_another_live_process_holds_is_not_recovered() {
    let a = apply_rig().await;
    let id = killed(&a).await;
    let dir = a.r.lm.run_dir(&id).unwrap();
    let (journal_before, report_before) = (std::fs::read(dir.join("journal.jsonl")).unwrap(), std::fs::read(dir.join("report.json")).unwrap());
    // Another daemon (here: the test's parent process, alive) holds the lock.
    let parent = std::os::unix::process::parent_id();
    let lock = journal::root(&a.r.lm.dirs.data).join(journal::LOCK);
    std::fs::write(&lock, json!({"pid": parent, "start": journal::start_time(parent), "run": id}).to_string()).unwrap();
    let held = std::fs::read(&lock).unwrap();
    a.r.lm.recover_migrations();
    assert_eq!(std::fs::read(dir.join("journal.jsonl")).unwrap(), journal_before, "no end line");
    assert_eq!(std::fs::read(dir.join("report.json")).unwrap(), report_before);
    assert_eq!(std::fs::read(&lock).unwrap(), held, "its lock is still there");
    // The same lock with the wrong start time is a dead daemon's: recovered.
    std::fs::write(&lock, json!({"pid": parent, "start": 1, "run": id}).to_string()).unwrap();
    a.r.lm.recover_migrations();
    assert_eq!(a.r.lm.run_view(&id).unwrap().state, State::Interrupted);
    assert!(!lock.exists());
}

#[test]
fn recovery_runs_after_the_port_is_bound() {
    // A source-order test (nothing better is possible without binding the daemon's real port): `serve` binds first and recovers after,
    // and nothing else calls it, so a second daemon that cannot bind never reaches it.
    let server = include_str!("../../server.rs");
    let serve = &server[server.find("pub async fn serve(").unwrap()..];
    let (bind, recover) = (serve.find("TcpListener::bind(").unwrap(), serve.find("recover_migrations()").unwrap());
    assert!(bind < recover, "recovery must come after the bind");
    // The start-up wiring is main.rs and the phases it calls (boot.rs, boot/): none of them recovers.
    for wiring in [include_str!("../../main.rs"), include_str!("../../app_state.rs"), include_str!("../../boot.rs"), include_str!("../../boot/logs.rs"), include_str!("../../boot/stores.rs"), include_str!("../../boot/tools.rs"), include_str!("../../boot/agent.rs"), include_str!("../../boot/services.rs")] {
        assert!(!wiring.contains("recover_migrations()"), "main.rs must not recover before the port is bound");
    }
}

#[tokio::test]
async fn continue_is_refused_after_a_failed_or_interrupted_undo_and_undo_again_goes_on() {
    let a = apply_rig().await;
    let run = run_through(&a, false).await;
    assert_eq!(run.attempt, "apply");
    let refusing = Arc::new(BadHost { inner: a.host.clone(), panic: false });
    a.r.lm.migrate_undo(test_click(), refusing, &run.id, UndoReq::default()).await.unwrap();
    idle(&a).await;
    let failed = a.r.lm.run_view(&run.id).unwrap();
    assert_eq!((failed.state, failed.attempt.as_str()), (State::Failed, "undo"));
    let refused = |r: Result<String, Refusal>| matches!(r, Err(Refusal::Conflict(m)) if m.contains("last attempt was an undo"));
    assert!(refused(a.r.lm.migrate_continue(test_click(), a.host.clone(), &run.id).await), "failed undo: no re-apply");
    // The same after a stop in the undo (the daemon died): the record says interrupted, the attempt is still the undo.
    let dir = a.r.lm.run_dir(&run.id).unwrap();
    let mut rec = serde_json::from_slice::<Value>(&std::fs::read(dir.join("report.json")).unwrap()).unwrap();
    rec["state"] = json!("interrupted");
    std::fs::write(dir.join("report.json"), rec.to_string()).unwrap();
    assert!(refused(a.r.lm.migrate_continue(test_click(), a.host.clone(), &run.id).await), "interrupted undo: no re-apply");
    assert_ne!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"), "nothing was applied again or undone");
    // Undo again finishes it, and what is listed is what was put back.
    a.r.lm.migrate_undo(test_click(), a.host.clone(), &run.id, UndoReq::default()).await.unwrap();
    idle(&a).await;
    let done = a.r.lm.run_view(&run.id).unwrap();
    assert_eq!(done.state, State::Undone, "{done:?}");
    assert_eq!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"));
}
