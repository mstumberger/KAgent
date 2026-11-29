//! The slot, the folder and the restart of a run (training.md section 3).

use std::sync::{Arc, RwLock};

use super::types::tests::test_config;
use super::types::{Pause, RunState, Stage};
use super::*;
use crate::local_models::pull::Refusal;

pub(crate) struct Rig {
    pub dir: tempfile::TempDir,
    pub t: Arc<Training>,
}

pub(crate) fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    let (events, _) = broadcast::channel(64);
    let t = Training::new(dir.path(), Arc::new(RwLock::new(Settings::defaults())), providers, events);
    Rig { dir, t }
}

#[tokio::test]
async fn a_started_run_has_a_folder_a_plan_and_a_state() {
    let r = rig();
    let s = r.t.start(test_config()).unwrap();
    r.t.wait_idle().await;
    let plan: Vec<types::Cell> = serde_json::from_str(&std::fs::read_to_string(r.t.store.file(&s.id, "plan.json")).unwrap()).unwrap();
    assert_eq!(plan.len(), 100);
    assert!(plan.iter().any(|c| c.heldout));
    assert_eq!(r.t.state(&s.id).unwrap().state, RunState::Paused);
    assert_eq!(r.t.summaries().len(), 1);
    assert_eq!(r.t.run_view(&s.id).unwrap()["label"], "rust-coder-9b-v1");
}

#[tokio::test]
async fn a_bad_config_makes_no_folder() {
    let r = rig();
    let mut c = test_config();
    c.name = "NO".into();
    assert!(matches!(r.t.start(c), Err(Refusal::Invalid(_))));
    assert!(r.t.store.ids().is_empty());
}

#[tokio::test]
async fn a_run_that_was_going_comes_back_paused_and_waits_for_a_click() {
    let r = rig();
    let s = r.t.store.create(&test_config()).unwrap();
    r.t.update(&s.id, |s| {
        s.state = RunState::Training;
        s.stage = Some(Stage::Training);
    });
    let again = Training::new(r.dir.path(), r.t.settings.clone(), r.t.providers.clone(), r.t.events.clone());
    again.restore();
    let back = again.state(&s.id).unwrap();
    assert_eq!(back.state, RunState::Paused);
    assert_eq!(back.stage, Some(Stage::Training), "it continues at the stage it was in");
    assert_eq!(back.pause.unwrap().kind, "restart");
    assert!(again.live_id().is_none(), "nothing runs until the owner clicks");
}

#[tokio::test]
async fn a_paused_run_is_cancelled_and_removed_and_an_id_is_never_a_path() {
    let r = rig();
    let s = r.t.store.create(&test_config()).unwrap();
    r.t.update(&s.id, |s| {
        s.state = RunState::Paused;
        s.pause = Some(Pause::new("owner", ""));
    });
    r.t.cancel(&s.id).unwrap();
    assert_eq!(r.t.state(&s.id).unwrap().state, RunState::Cancelled);
    assert!(matches!(r.t.cancel(&s.id), Err(Refusal::Conflict(_))), "twice");
    r.t.remove(&s.id).unwrap();
    assert!(r.t.state(&s.id).is_none() && !r.t.store.run_dir(&s.id).exists());
    assert!(r.t.state("../x").is_none());
    assert!(matches!(r.t.remove("r-nothing"), Err(Refusal::Missing(_))));
}
