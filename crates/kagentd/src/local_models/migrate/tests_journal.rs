//! The journal read back is data (local-models.md section 13D.4): a tampered path is refused, a stop between a step and its line is
//! recovered, and a file that appeared at the target is never replaced.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::files;
use super::http::test_click;
use super::journal;
use super::run::{Run, State};
use super::tests_apply::{apply_rig, exdev, report_model, run_through, setting, ARig};
use super::undo::UndoReq;
use super::super::tests_router::wait_for;

async fn undo(a: &ARig, id: &str) -> Run {
    a.r.lm.migrate_undo(test_click(), a.host.clone(), id, UndoReq::default()).await.unwrap();
    wait_for("the undo to end", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
    a.r.lm.run_view(id).unwrap()
}

/// The end of a test that ran the router: no more starts, a restart that the undo asked for (a task of its own) is waited for, and
/// the router is stopped. Else that task writes into the test's folder while it is deleted, and the folder stays in `/tmp`.
async fn finish(a: &ARig) {
    a.r.lm.shutdown().await;
    let _one = a.r.lm.router.starting.lock().await;
    a.r.lm.stop_router().await;
}

fn target(run: &Run, name: &str) -> PathBuf {
    PathBuf::from(report_model(run, name)["target"].as_str().unwrap())
}

/// Rewrite the journal of a run line by line; a line `f` answers `None` for is dropped.
fn edit_journal(a: &ARig, id: &str, mut f: impl FnMut(Value) -> Option<Value>) {
    let path = a.r.lm.run_dir(id).unwrap().join("journal.jsonl");
    let text = std::fs::read_to_string(&path).unwrap();
    let out: Vec<String> = text.lines().filter_map(|l| f(serde_json::from_str(l).unwrap())).map(|v| v.to_string()).collect();
    std::fs::write(&path, out.join("\n") + "\n").unwrap();
}

fn undo_rows(run: &Run) -> Vec<Value> {
    run.report.as_ref().unwrap().undo.clone()
}

/// The `done` line of the file intent of `target` as the journal holds it, changed by `f`.
fn tamper_done(a: &ARig, run: &Run, t: &Path, mut f: impl FnMut(&mut Value)) {
    let seq = journal::read(&a.r.lm.run_dir(&run.id).unwrap()).iter().find(|l| l.step == "file" && l.phase == "intent" && l.data["target"] == json!(t)).unwrap().seq;
    edit_journal(a, &run.id, |mut v| {
        if v["seq"] == json!(seq) && v["phase"] == "done" {
            f(&mut v["data"]);
        }
        Some(v)
    });
}

#[tokio::test]
async fn a_journal_that_names_a_file_outside_the_models_folder_is_refused() {
    let a = apply_rig().await;
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::Done);
    let q = target(&run, "qwen2.5:7b-instruct");
    let outside = a._d.path().join("precious.gguf");
    std::fs::write(&outside, b"the owner's own model").unwrap();
    let m = std::fs::metadata(&outside).unwrap();
    use std::os::unix::fs::MetadataExt;
    // The journal says the run placed it: its device, inode and size match, so only the path check can stop the removal.
    tamper_done(&a, &run, &q, |d| {
        d["target"] = json!(outside);
        d["dev"] = json!(m.dev());
        d["ino"] = json!(m.ino());
        d["size"] = json!(m.len());
        d["how"] = json!("copy");
    });
    let done = undo(&a, &run.id).await;
    assert_eq!(std::fs::read(&outside).unwrap(), b"the owner's own model");
    assert!(undo_rows(&done).iter().any(|u| u["what"] == json!(outside.display().to_string()) && u["result"] == "left" && u["why"].as_str().unwrap().contains("refused")), "{:?}", undo_rows(&done));
}

#[tokio::test]
async fn a_dotdot_a_wrong_extension_and_a_link_on_the_way_are_refused() {
    let a = apply_rig().await;
    let run = run_through(&a, false).await;
    let (q, big) = (target(&run, "qwen2.5:7b-instruct"), target(&run, "qwen4:35b"));
    use std::os::unix::fs::MetadataExt;
    // (1) `..` that comes back to the real file.
    let dotdot = q.parent().unwrap().join("../").join(q.parent().unwrap().file_name().unwrap()).join(q.file_name().unwrap());
    tamper_done(&a, &run, &q, |d| d["target"] = json!(dotdot));
    // (2) A real file of the run under a name that is not a .gguf.
    let renamed = big.with_extension("bin");
    std::fs::rename(&big, &renamed).unwrap();
    tamper_done(&a, &run, &big, |d| d["target"] = json!(renamed));
    let done = undo(&a, &run.id).await;
    assert!(q.exists() && renamed.exists(), "{:?}", undo_rows(&done));
    let rows = undo_rows(&done);
    assert_eq!(rows.iter().filter(|u| u["kind"] == "file" && u["why"].as_str().is_some_and(|w| w.contains("refused"))).count(), 2, "{rows:?}");
    // (3) The folder of the target is a link to a folder outside; the file moved there keeps its inode, so only the path check helps.
    let a = apply_rig().await;
    let run = run_through(&a, false).await;
    let q = target(&run, "qwen2.5:7b-instruct");
    let elsewhere = a._d.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::rename(&q, elsewhere.join(q.file_name().unwrap())).unwrap();
    let folder = q.parent().unwrap().to_path_buf();
    std::fs::remove_dir(&folder).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();
    assert!(std::fs::symlink_metadata(&q).unwrap().file_type().is_file() && std::fs::metadata(&q).unwrap().ino() > 0);
    let done = undo(&a, &run.id).await;
    assert!(elsewhere.join(q.file_name().unwrap()).exists(), "{:?}", undo_rows(&done));
    assert!(undo_rows(&done).iter().any(|u| u["why"].as_str().is_some_and(|w| w.contains("refused"))), "{:?}", undo_rows(&done));
}

#[tokio::test]
async fn a_journal_that_names_another_file_for_a_ref_is_refused() {
    let a = apply_rig().await;
    let run = run_through(&a, false).await;
    let new = journal::read(&a.r.lm.run_dir(&run.id).unwrap()).iter().find(|l| l.step == "ref" && l.phase == "intent" && l.data["file"].is_string()).unwrap().data["new"].as_str().unwrap().to_string();
    let evil = a._d.path().join("evil.md");
    std::fs::write(&evil, format!("---\nmodel: {new}\n---\n")).unwrap();
    edit_journal(&a, &run.id, |mut v| {
        if v["step"] == "ref" && v["data"]["file"].is_string() {
            v["data"]["file"] = json!(evil);
            v["data"]["line"] = json!(2);
        }
        Some(v)
    });
    let done = undo(&a, &run.id).await;
    assert_eq!(std::fs::read_to_string(&evil).unwrap(), format!("---\nmodel: {new}\n---\n"), "a file that is not a profile is not rewritten");
    assert!(undo_rows(&done).iter().any(|u| u["kind"] == "ref" && u["why"].as_str().is_some_and(|w| w.contains("refused"))), "{:?}", undo_rows(&done));
}

/// The run is killed after the files step, with the line of one file cut off (the stop came between the placing and `done`).
async fn killed_between_the_file_and_its_line(copy: bool) -> (ARig, String, PathBuf) {
    let mut a = apply_rig().await;
    if copy {
        std::sync::Arc::get_mut(&mut a.r.lm).unwrap().migrations.cfg.link = exdev;
    }
    *a.r.lm.migrations.cfg.kill_after.lock().unwrap() = Some("files");
    let p = a.r.lm.migrate_preview(None).await;
    let id = a.r.lm.migrate_apply(test_click(), a.host.clone(), super::apply::ApplyReq { plan_id: p.plan_id, copy, folder: None }).await.unwrap();
    wait_for("the kill", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
    let dir = a.r.lm.run_dir(&id).unwrap();
    let lines = journal::read(&dir);
    let l = lines.iter().find(|l| l.step == "file" && l.phase == "intent" && l.data["target"].as_str().unwrap().contains("qwen2.5-7b")).unwrap();
    let (seq, t) = (l.seq, PathBuf::from(l.data["target"].as_str().unwrap()));
    edit_journal(&a, &id, |v| if v["seq"] == json!(seq) && v["phase"] == "done" { None } else { Some(v) });
    // A copy's entry in shards.json is written after the line: it was not written either.
    a.r.lm.forget_checked(std::slice::from_ref(&t));
    assert!(t.exists());
    a.r.lm.recover_migrations();
    (a, id, t)
}

#[tokio::test]
async fn undo_takes_out_a_file_whose_line_was_never_written_link_and_copy() {
    for copy in [false, true] {
        let (a, id, t) = killed_between_the_file_and_its_line(copy).await;
        let run = undo(&a, &id).await;
        assert_eq!(run.state, State::Undone, "{run:?}");
        assert!(!t.exists(), "copy={copy}: the placed file goes with the run");
        assert!(a.r.lm.run_view(&id).is_some());
    }
}

#[tokio::test]
async fn continue_after_a_stop_between_the_file_and_its_line_makes_no_second_copy() {
    for copy in [false, true] {
        let (a, id, t) = killed_between_the_file_and_its_line(copy).await;
        assert_eq!(a.r.lm.run_view(&id).unwrap().state, State::Interrupted);
        a.r.lm.migrate_continue(test_click(), a.host.clone(), &id).await.unwrap();
        wait_for("the continue to end", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
        let run = a.r.lm.run_view(&id).unwrap();
        assert_eq!(run.state, State::Done, "{run:?}");
        let q = report_model(&run, "qwen2.5:7b-instruct");
        assert_eq!(PathBuf::from(q["target"].as_str().unwrap()), t, "copy={copy}: the same folder, not <slug>-<hex6>");
        let folders: Vec<String> = std::fs::read_dir(a.r.lm.models_dir().join("kagent/from-ollama")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(folders.iter().filter(|f| f.starts_with("qwen2.5-7b")).count(), 1, "{folders:?}");
        assert_eq!(q["result"], "moved");
    }
}

#[tokio::test]
async fn undo_puts_back_a_ref_whose_line_was_never_written() {
    let a = apply_rig().await;
    let run = run_through(&a, false).await;
    assert_ne!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"));
    // The stop came after the settings were saved and before any `done` line of the refs, and before `end`.
    edit_journal(&a, &run.id, |v| if (v["step"] == "ref" && v["phase"] == "done") || v["step"] == "end" { None } else { Some(v) });
    let run = undo(&a, &run.id).await;
    assert_eq!(run.state, State::Undone, "{run:?}");
    assert_eq!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"));
    assert_eq!(setting(&a, "visionModel"), json!("ollama::qwen2.5vl:7b"));
    assert!(std::fs::read_to_string(a.r.lm.dirs.config.join("agents/big.md")).unwrap().contains("model: ollama::qwen4:35b"));
}

#[test]
fn a_file_that_appeared_at_the_target_is_never_replaced() {
    let d = tempfile::tempdir().unwrap();
    let (temp, target) = (d.path().join("m.gguf.migrating"), d.path().join("m.gguf"));
    std::fs::write(&temp, b"ours").unwrap();
    std::fs::write(&target, b"the owner's, put there meanwhile").unwrap();
    let e = files::into_place(&temp, &target).unwrap_err();
    assert!(matches!(&e, files::Fail::Bad(m) if m.contains("appeared meanwhile")), "{e:?}");
    assert_eq!(std::fs::read(&target).unwrap(), b"the owner's, put there meanwhile");
    assert!(!temp.exists(), "the temp is removed");
    // Free target: in place, and the temp is gone.
    std::fs::remove_file(&target).unwrap();
    std::fs::write(&temp, b"ours").unwrap();
    files::into_place(&temp, &target).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"ours");
    assert!(!temp.exists());
    // A link is refused too (a link at the target is an entry like any other).
    std::fs::write(&temp, b"ours").unwrap();
    std::fs::remove_file(&target).unwrap();
    std::os::unix::fs::symlink("/nonexistent", &target).unwrap();
    assert!(files::into_place(&temp, &target).is_err());
    assert!(std::fs::symlink_metadata(&target).unwrap().file_type().is_symlink());
}

#[tokio::test]
async fn the_store_is_unchanged_after_an_undo_of_a_link_run_and_of_a_copy_run() {
    for copy in [false, true] {
        let mut a = apply_rig().await;
        if copy {
            std::sync::Arc::get_mut(&mut a.r.lm).unwrap().migrations.cfg.link = exdev;
        }
        let before = a.store.snapshot();
        let run = run_through(&a, copy).await;
        assert_eq!(run.state, State::Done, "{run:?}");
        assert_eq!(a.store.snapshot(), before, "copy={copy}: after the apply");
        let done = undo(&a, &run.id).await;
        assert_eq!(done.state, State::Undone, "{done:?}");
        assert_eq!(a.store.snapshot(), before, "copy={copy}: after the undo");
        finish(&a).await;
    }
}

#[tokio::test]
async fn a_run_killed_after_the_router_or_after_the_refs_is_interrupted_continues_and_undoes() {
    for step in ["router", "refs"] {
        let a = apply_rig().await;
        *a.r.lm.migrations.cfg.kill_after.lock().unwrap() = Some(step);
        let p = a.r.lm.migrate_preview(None).await;
        let id = a.r.lm.migrate_apply(test_click(), a.host.clone(), super::apply::ApplyReq { plan_id: p.plan_id, copy: false, folder: None }).await.unwrap();
        wait_for("the kill", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
        a.r.lm.recover_migrations();
        let run = a.r.lm.run_view(&id).unwrap();
        assert_eq!(run.state, State::Interrupted, "{step}: {run:?}");
        assert!(run.error.as_deref().unwrap().contains(step), "{step}: {:?}", run.error);
        a.r.lm.migrate_continue(test_click(), a.host.clone(), &id).await.unwrap();
        wait_for("the continue to end", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
        let run = a.r.lm.run_view(&id).unwrap();
        assert_eq!(run.state, State::Done, "{step}: {run:?}");
        let router = a.r.providers.kagent_router().unwrap().id;
        assert!(setting(&a, "chatModel").as_str().unwrap().starts_with(&format!("{router}::")), "{step}");
        let run = undo(&a, &id).await;
        assert_eq!(run.state, State::Undone, "{step}: {run:?}");
        assert_eq!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"), "{step}");
        assert_eq!(setting(&a, "visionModel"), json!("ollama::qwen2.5vl:7b"), "{step}");
        finish(&a).await;
    }
}
