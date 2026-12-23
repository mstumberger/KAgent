//! Undo, continue, the backup's removal and an interrupted run (local-models.md section 13D.4; a migration), against the same rig as
//! apply (fake store from documentation, not recorded; fake router): undo puts back only what is still as the run left it, keeps the
//! last copy unless ticked, refuses an older run first; a killed run is `interrupted` with only its own temps removed, and continues.

use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;

use super::apply::Host;
use super::files;
use super::http::test_click;
use super::journal;
use super::run::State;
use super::tests_apply::{apply_rig, report_model, run_through, setting, ARig, TestHost};
use super::tests_plan::patch;
use super::undo::UndoReq;
use super::super::pull::Refusal;
use super::super::tests_router::wait_for;

async fn undo(a: &ARig, id: &str, delete_last: bool) -> Result<super::run::Run, Refusal> {
    a.r.lm.migrate_undo(test_click(), a.host.clone(), id, UndoReq { delete_last_copy: delete_last }).await?;
    wait_for("the undo to end", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
    Ok(a.r.lm.run_view(id).unwrap())
}

fn target(run: &super::run::Run, name: &str) -> PathBuf {
    PathBuf::from(report_model(run, name)["target"].as_str().unwrap())
}

#[tokio::test]
async fn undo_puts_back_the_refs_the_profile_and_the_provider_and_removes_the_files_it_made() {
    let a = apply_rig().await;
    // Nothing else names the Ollama provider: the run turns it off, the undo turns it on again.
    patch(&a.r, json!({"memory": {"embeddingModel": "openai::text-embedding-3-small"}}));
    let before = a.store.snapshot();
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::Done);
    assert!(!a.r.providers.provider("ollama").unwrap().enabled, "{:?}", run.report.as_ref().unwrap().providers);
    let q = target(&run, "qwen2.5:7b-instruct");
    assert!(q.exists());
    let run = undo(&a, &run.id, false).await.unwrap();
    assert_eq!(run.state, State::Undone, "{run:?}");
    assert_eq!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"));
    assert_eq!(setting(&a, "visionModel"), json!("ollama::qwen2.5vl:7b"));
    assert!(std::fs::read_to_string(a.r.lm.dirs.config.join("agents/big.md")).unwrap().contains("model: ollama::qwen4:35b"));
    assert!(a.r.providers.provider("ollama").unwrap().enabled);
    assert!(!q.exists() && !q.parent().unwrap().exists(), "the file and its folder are gone");
    assert!(!a.r.lm.known_files().iter().any(|k| k.path == q), "its shards.json entry is gone");
    assert_eq!(a.store.snapshot(), before, "Ollama's store is as it was");
    // The backup stays until the owner deletes it; undoing twice is refused.
    let dir = a.r.lm.run_dir(&run.id).unwrap();
    assert!(dir.join("backup/providers.json").exists());
    assert!(matches!(a.r.lm.migrate_undo(test_click(), a.host.clone(), &run.id, UndoReq::default()).await, Err(Refusal::Conflict(m)) if m.contains("undone already")));
    a.r.lm.migrate_delete_backup(test_click(), &run.id).unwrap();
    assert!(!dir.join("backup").exists());
}

#[tokio::test]
async fn a_ref_changed_since_is_left_and_the_last_copy_stays_unless_ticked() {
    let a = apply_rig().await;
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::Done);
    patch(&a.r, json!({"chatModel": "openai::gpt-4o"}));
    // Ollama's own copy of the projector-less chat model is gone (the owner removed it): the link is the last copy.
    let q = target(&run, "qwen2.5:7b-instruct");
    let lines = journal::read(&a.r.lm.run_dir(&run.id).unwrap());
    let hex = lines.iter().find(|l| l.step == "file" && l.phase == "intent" && l.data["target"] == json!(q)).unwrap().data["blob"].as_str().unwrap().to_string();
    std::fs::remove_file(a.store.blobs().join(format!("sha256-{hex}"))).unwrap();
    let done = undo(&a, &run.id, false).await.unwrap();
    assert_eq!(setting(&a, "chatModel"), json!("openai::gpt-4o"), "changed since: left");
    let undone = done.report.as_ref().unwrap().undo.clone();
    assert!(undone.iter().any(|u| u["what"] == "chatModel" && u["result"] == "left"), "{undone:?}");
    assert!(q.exists(), "the last copy stays");
    assert!(undone.iter().any(|u| u["kind"] == "file" && u["result"] == "left" && u["why"].as_str().unwrap().contains("last copy")));
    // The vision model and the profile were put back all the same.
    assert_eq!(setting(&a, "visionModel"), json!("ollama::qwen2.5vl:7b"));
}

#[tokio::test]
async fn the_last_copy_goes_only_with_the_tick() {
    let a = apply_rig().await;
    let run = run_through(&a, false).await;
    let q = target(&run, "qwen2.5:7b-instruct");
    let lines = journal::read(&a.r.lm.run_dir(&run.id).unwrap());
    let hex = lines.iter().find(|l| l.step == "file" && l.phase == "intent" && l.data["target"] == json!(q)).unwrap().data["blob"].as_str().unwrap().to_string();
    std::fs::remove_file(a.store.blobs().join(format!("sha256-{hex}"))).unwrap();
    undo(&a, &run.id, true).await.unwrap();
    assert!(!q.exists());
}

#[tokio::test]
async fn an_older_run_is_undone_only_after_the_newer_one() {
    let a = apply_rig().await;
    let first = run_through(&a, false).await;
    // A second run (nothing left to move but the refs that still name Ollama: the embedding stays) gets a newer folder.
    let second = run_through(&a, false).await;
    assert_ne!(first.id, second.id);
    assert!(matches!(a.r.lm.migrate_undo(test_click(), a.host.clone(), &first.id, UndoReq::default()).await, Err(Refusal::Conflict(m)) if m == "undo the newer run first"));
    assert_eq!(undo(&a, &second.id, false).await.unwrap().state, State::Undone);
    assert_eq!(undo(&a, &first.id, false).await.unwrap().state, State::Undone);
    assert_eq!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"));
}

#[tokio::test]
async fn a_killed_run_is_interrupted_its_own_temps_go_and_continue_finishes_it() {
    let a = apply_rig().await;
    *a.r.lm.migrations.cfg.kill_after.lock().unwrap() = Some("files");
    let p = a.r.lm.migrate_preview(None).await;
    let id = a.r.lm.migrate_apply(test_click(), a.host.clone(), super::apply::ApplyReq { plan_id: p.plan_id, copy: false, folder: None }).await.unwrap();
    wait_for("the kill", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
    let dir = a.r.lm.run_dir(&id).unwrap();
    let lock = journal::root(&a.r.lm.dirs.data).join(journal::LOCK);
    assert!(lock.exists(), "a killed daemon leaves its lock");
    assert_ne!(journal::read(&dir).last().unwrap().step, "end");
    // A temp the journal names (a link that was half made) and one it does not name.
    let lines = journal::read(&dir);
    let named = PathBuf::from(lines.iter().find(|l| l.step == "file").unwrap().data["target"].as_str().unwrap());
    let ours = files::temp_of(&named);
    std::fs::write(&ours, b"half").unwrap();
    let foreign = a.r.lm.models_dir().join("someone.gguf.migrating");
    std::fs::write(&foreign, b"not ours").unwrap();
    a.r.lm.recover_migrations();
    let run = a.r.lm.run_view(&id).unwrap();
    assert_eq!(run.state, State::Interrupted);
    assert!(run.error.as_deref().unwrap().contains("files"), "{:?}", run.error);
    assert!(!ours.exists() && foreign.exists(), "only the temps its journal names");
    assert!(!lock.exists());
    assert_eq!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"), "nothing continued by itself");
    a.r.lm.migrate_continue(test_click(), a.host.clone(), &id).await.unwrap();
    wait_for("the continue to end", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
    let run = a.r.lm.run_view(&id).unwrap();
    assert_eq!(run.state, State::Done, "{run:?}");
    assert_eq!(report_model(&run, "qwen2.5:7b-instruct")["result"], "moved", "already linked: moved");
    assert!(setting(&a, "chatModel").as_str().unwrap().ends_with(report_model(&run, "qwen2.5:7b-instruct")["presetId"].as_str().unwrap()));
    // A done run has nothing to continue; its undo still sees every attempt's journal.
    assert!(matches!(a.r.lm.migrate_continue(test_click(), a.host.clone(), &id).await, Err(Refusal::Conflict(_))));
    let run = undo(&a, &id, false).await.unwrap();
    assert_eq!(run.state, State::Undone);
    assert!(!named.exists());
    assert_eq!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"));
}

#[tokio::test]
async fn a_project_rule_that_allows_ollama_gets_the_router_after_it_and_undo_takes_it_out() {
    let a = apply_rig().await;
    let proj = a._d.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let folder = std::fs::canonicalize(&proj).unwrap().display().to_string();
    patch(&a.r, json!({"projectRules": {"rules": {folder.clone(): {"providers": ["ollama", "openai"]}}}}));
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::Done);
    let router = a.r.providers.kagent_router().unwrap().id;
    let providers = || setting(&a, "projectRules")["rules"][&folder]["providers"].clone();
    assert_eq!(providers(), json!(["ollama", router, "openai"]), "right after the Ollama id");
    assert_eq!(run.report.as_ref().unwrap().project_rules, vec![json!({"folder": folder, "added": router})]);
    let undone = undo(&a, &run.id, false).await.unwrap();
    assert_eq!(undone.state, State::Undone, "{undone:?}");
    assert_eq!(providers(), json!(["ollama", "openai"]));
}

/// A host whose settings write is refused (a role check that fails, a disk that is full).
struct RefusingHost(Arc<TestHost>);

#[async_trait::async_trait]
impl Host for RefusingHost {
    async fn write_settings(&self, _patch: serde_json::Value) -> Result<(), String> {
        Err("refused for the test".into())
    }

    fn settings_file(&self) -> PathBuf {
        self.0.settings_file()
    }

    fn providers_file(&self) -> PathBuf {
        self.0.providers_file()
    }
}

/// The hex of the blob a target was made from.
fn blob_hex(a: &ARig, run: &super::run::Run, target: &std::path::Path) -> String {
    let lines = journal::read(&a.r.lm.run_dir(&run.id).unwrap());
    lines.iter().find(|l| l.step == "file" && l.phase == "intent" && l.data["target"] == json!(target)).unwrap().data["blob"].as_str().unwrap().to_string()
}

fn undo_rows(run: &super::run::Run) -> Vec<serde_json::Value> {
    run.report.as_ref().unwrap().undo.clone()
}

#[tokio::test]
async fn an_undo_whose_settings_are_not_saved_removes_no_file() {
    let a = apply_rig().await;
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::Done);
    let q = target(&run, "qwen2.5:7b-instruct");
    let router_ref = setting(&a, "chatModel");
    a.r.lm.migrate_undo(test_click(), Arc::new(RefusingHost(a.host.clone())), &run.id, UndoReq::default()).await.unwrap();
    wait_for("the undo to end", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
    let run = a.r.lm.run_view(&run.id).unwrap();
    assert_eq!(run.state, State::Failed, "{run:?}");
    assert!(run.error.as_deref().unwrap().contains("settings were not put back"), "{:?}", run.error);
    assert!(q.exists(), "the file stays: a setting still names its preset");
    assert_eq!(setting(&a, "chatModel"), router_ref, "the settings are as the run left them");
    let rows = undo_rows(&run);
    assert!(rows.iter().any(|u| u["kind"] == "file" && u["result"] == "left" && u["why"].as_str().unwrap().contains("not put back")), "{rows:?}");
    assert!(rows.iter().any(|u| u["kind"] == "ref" && u["result"] == "left"), "{rows:?}");
    // The owner can undo again once the settings can be written.
    let run = undo(&a, &run.id, false).await.unwrap();
    assert_eq!(run.state, State::Undone, "{run:?}");
    assert!(!q.exists());
}

#[tokio::test]
async fn a_copy_is_the_last_copy_unless_ollamas_blob_is_still_there() {
    let mut a = apply_rig().await;
    Arc::get_mut(&mut a.r.lm).unwrap().migrations.cfg.link = super::tests_apply::exdev;
    let run = run_through(&a, true).await;
    let (q, big) = (target(&run, "qwen2.5:7b-instruct"), target(&run, "qwen4:35b"));
    assert_eq!(report_model(&run, "qwen2.5:7b-instruct")["how"], "copy");
    assert_eq!(std::fs::metadata(&q).unwrap().nlink(), 1);
    // Ollama's blob of one is gone, the other is still there.
    std::fs::remove_file(a.store.blobs().join(format!("sha256-{}", blob_hex(&a, &run, &q)))).unwrap();
    let done = undo(&a, &run.id, false).await.unwrap();
    assert!(q.exists(), "the only copy stays");
    assert!(undo_rows(&done).iter().any(|u| u["what"] == json!(q.display().to_string()) && u["why"].as_str().unwrap_or("").contains("last copy")), "{:?}", undo_rows(&done));
    assert!(!big.exists(), "a copy whose original is still in Ollama's store goes");
}

#[tokio::test]
async fn a_copy_whose_ollama_blob_is_gone_goes_with_the_tick() {
    let mut a = apply_rig().await;
    Arc::get_mut(&mut a.r.lm).unwrap().migrations.cfg.link = super::tests_apply::exdev;
    let run = run_through(&a, true).await;
    let q = target(&run, "qwen2.5:7b-instruct");
    std::fs::remove_file(a.store.blobs().join(format!("sha256-{}", blob_hex(&a, &run, &q)))).unwrap();
    let done = undo(&a, &run.id, true).await.unwrap();
    assert_eq!(done.state, State::Undone, "{done:?}");
    assert!(!q.exists());
}

#[tokio::test]
async fn a_profile_that_names_the_preset_keeps_its_file() {
    let a = apply_rig().await;
    let run = run_through(&a, false).await;
    let router = a.r.providers.kagent_router().unwrap().id;
    let q = target(&run, "qwen2.5:7b-instruct");
    let preset = report_model(&run, "qwen2.5:7b-instruct")["presetId"].as_str().unwrap().to_string();
    // The owner added a profile after the run that names the preset (and a longer id that only starts the same).
    std::fs::write(a.r.lm.dirs.config.join("agents/mine.md"), format!("---\nname: mine\nmodel: {router}::{preset}\n---\nx\n")).unwrap();
    std::fs::write(a.r.lm.dirs.config.join("workflows/w.yaml"), format!("members:\n  - model: {router}::{preset}-longer\n")).ok();
    let done = undo(&a, &run.id, false).await.unwrap();
    assert!(q.exists(), "{:?}", undo_rows(&done));
    assert!(undo_rows(&done).iter().any(|u| u["kind"] == "file" && u["why"].as_str().unwrap_or("").contains("mine.md")), "{:?}", undo_rows(&done));
}
