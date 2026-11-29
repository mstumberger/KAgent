//! The fixes and what is never touched (docs/specs/health.md sections 4 and 6), on temporary folders. No test runs a
//! real cleanup and none needs root.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use super::collect::*;
use super::fix::*;
use super::fix_exec::*;
use super::model::*;
use super::samples::*;
use super::tests::{machine, test_env};
use crate::journal::ChangeJournal;
use crate::tool::{ResultKind, ToolContext, ToolServices};
use crate::tools::privop::PrivClient;
use crate::tools::undo::run_undo;

pub(super) struct World {
    pub(super) _d: tempfile::TempDir,
    #[allow(dead_code)] // used by tests_never.rs
    pub(super) root: PathBuf,
    pub(super) env: Env,
    pub(super) ctx: ToolContext,
    pub(super) journal: Arc<ChangeJournal>,
}

pub(super) fn world() -> World {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().to_path_buf();
    let env = Env { now: chrono::Utc::now().timestamp(), pm: crate::platform::PackageManager::Unknown, ..test_env(&root) };
    for p in [&env.home, &root.join("tmp"), &env.crash_dir, &root.join("proc"), &root.join("outside")] {
        std::fs::create_dir_all(p).unwrap();
    }
    let journal = Arc::new(ChangeJournal::new(root.join("journal")).unwrap());
    let mut ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 24_000);
    ctx.services = Some(Arc::new(ToolServices::new(journal.clone(), Arc::new(PrivClient::new()))));
    World { _d: d, root, env, ctx, journal }
}

/// A runner that records what it was asked and answers with nothing.
pub(super) struct Rec(Mutex<Vec<Vec<String>>>);

#[async_trait]
impl Runner for Rec {
    async fn run(&self, argv: &[&str]) -> Ran {
        self.0.lock().unwrap().push(argv.iter().map(|s| s.to_string()).collect());
        Ran::Out(String::new())
    }
}

pub(super) fn plan(items: Vec<Item>) -> Plan {
    Plan { id: "test".into(), items, kept: vec![] }
}

#[allow(dead_code)] // used by tests_never.rs
pub(super) fn age(path: &Path, secs: u64) {
    let t = std::time::SystemTime::now() - std::time::Duration::from_secs(secs);
    std::fs::File::options().write(true).open(path).unwrap().set_modified(t).unwrap();
}

pub(super) async fn run(w: &World, items: Vec<Item>, named: &[PathBuf]) -> Vec<Outcome> {
    execute(&plan(items), &w.env, &w.ctx, &Rec(Default::default()), named).await
}

#[allow(dead_code)] // used by tests_never.rs
pub(super) fn skipped(o: &Outcome) -> bool {
    matches!(o, Outcome::Skipped { .. })
}

#[tokio::test]
async fn the_triage_fix_backs_up_edits_journals_rechecks_and_can_be_undone() {
    let w = world();
    let sess = w.env.home.join(".config/session");
    let auto = w.env.home.join(".config/autostart");
    std::fs::create_dir_all(&sess).unwrap();
    std::fs::create_dir_all(&auto).unwrap();
    std::fs::write(sess.join("ksmserver_1"), TRIAGE_SESSION).unwrap();
    let desktop = "[Desktop Entry]\nName=Helper\nExec=/opt/idea/jbr/lib/chrome_crashpad_handler --x\n";
    std::fs::write(auto.join("helper.desktop"), desktop).unwrap();
    let m = machine(Some(Ran::Out(triage_json(w.env.now))), "", "Archived and active journals take up 8.0M in the file system.\n", None, None);

    // the card first: exactly what changes, and what is only shown
    let card = preview_fix(&m, &w.env, "crash:jcef_helper", &[]).await;
    assert!(card.contains("ksmserver_1") && card.contains("helper.desktop") && card.contains("NOT run by KAgent") && card.contains("sudo find"), "{card}");
    assert!(sess.join("ksmserver_1").exists() && std::fs::read_to_string(sess.join("ksmserver_1")).unwrap() == TRIAGE_SESSION, "the preview changed nothing");

    let out = fix_with(&m, &w.env, &w.ctx, "crash:jcef_helper", &[]).await;
    assert_eq!(out.kind, ResultKind::Partial, "{}", out.content);
    for word in ["not yet confirmed", "next login", "Re-check: crash:jcef_helper is still listed", "commands for you"] {
        assert!(out.content.contains(word), "{word} missing in {}", out.content);
    }
    assert!(!out.content.contains("a part KAgent can do"), "nothing is left for KAgent to remove: {}", out.content);
    // the session file lost the two crash-handler groups and kept konsole, renumbered
    let now = std::fs::read_to_string(sess.join("ksmserver_1")).unwrap();
    assert!(!now.contains("crashpad") && now.contains("konsole") && now.contains("count=1"), "{now}");
    assert!(!auto.join("helper.desktop").exists());
    // a backup next to each edited or removed file, with the old content
    let baks: Vec<PathBuf> = std::fs::read_dir(&sess).unwrap().chain(std::fs::read_dir(&auto).unwrap()).flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains(".kagent-bak-")).collect();
    assert_eq!(baks.len(), 2, "{baks:?}");
    assert!(baks.iter().any(|b| std::fs::read_to_string(b).unwrap() == TRIAGE_SESSION) && baks.iter().any(|b| std::fs::read_to_string(b).unwrap() == desktop));
    // a journal entry for each, with an undo; Changes undoes both
    let changes = w.journal.list(10);
    assert_eq!(changes.len(), 2);
    assert!(changes.iter().all(|c| c.tool == "health" && !c.privileged && c.undo.is_some()));
    for c in &changes {
        let r = run_undo(&w.ctx, &c.id).await.unwrap();
        assert!(!r.is_error, "{}", r.content);
    }
    assert_eq!(std::fs::read_to_string(sess.join("ksmserver_1")).unwrap(), TRIAGE_SESSION);
    assert_eq!(std::fs::read_to_string(auto.join("helper.desktop")).unwrap(), desktop);
}

#[tokio::test]
async fn a_fix_that_is_all_refused_changes_nothing_and_says_not_done() {
    let w = world();
    let m = machine(Some(Ran::Out(triage_json(w.env.now))), "", "8M", None, None);
    let out = fix_with(&m, &w.env, &w.ctx, "crash:jcef_helper", &[]).await;
    assert_eq!(out.kind, ResultKind::NotDone, "no entries to remove: {}", out.content);
    for id in ["disk:containers", "units:system", "crash:other", "nope", "disk:journal"] {
        let o = fix_with(&m, &w.env, &w.ctx, id, &[]).await;
        assert_eq!(o.kind, ResultKind::NotDone, "{id}: {}", o.content);
    }
    assert!(w.journal.list(5).is_empty());
}

#[tokio::test]
async fn a_known_cache_goes_to_the_trash_and_can_be_put_back() {
    let w = world();
    let cache = w.env.home.join(".cache/pip");
    std::fs::create_dir_all(cache.join("http")).unwrap();
    std::fs::write(cache.join("http/x"), "data").unwrap();
    let out = run(&w, vec![Item::TrashPath { path: cache.clone(), expected_parent: w.env.home.join(".cache"), bytes: 4096, kind: TrashKind::Cache }], &[]).await;
    assert!(matches!(&out[0], Outcome::Done { moved: 4096, freed: 0, .. }), "{out:?}");
    assert!(!cache.exists() && w.env.trash.join("files/pip/http/x").exists());
    assert!(w.env.trash.join("info/pip.trashinfo").exists());
    let c = w.journal.list(1).remove(0);
    assert!(run_undo(&w.ctx, &c.id).await.unwrap().content.contains("moved back"));
    assert!(cache.join("http/x").exists());
    // undo again is refused (it is applied once), and undo onto an occupied place does not overwrite
    let out = run(&w, vec![Item::TrashPath { path: cache.clone(), expected_parent: w.env.home.join(".cache"), bytes: 1, kind: TrashKind::Cache }], &[]).await;
    assert!(matches!(out[0], Outcome::Done { .. }));
    std::fs::create_dir_all(&cache).unwrap();
    let c = w.journal.list(1).remove(0);
    let r = run_undo(&w.ctx, &c.id).await.unwrap();
    assert!(r.is_error && r.content.contains("not overwritten"), "{}", r.content);
}

