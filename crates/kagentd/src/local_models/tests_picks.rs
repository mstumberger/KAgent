//! The owner's list against a fake Hub (local-models.md section 12).

use std::sync::Arc;

use serde_json::{json, Value};

use super::hub::fake::FakeHub;
use super::hub::Hub;
use super::picks::seed;
use super::pull::Refusal;
use super::tests::{gpu, rig, Rig};

const REPO_JSON: &str = include_str!("hub/fixtures/repo.json");
const ID: &str = "mradermacher/Qwen3-VL-8B-GLM-4.7-Flash-Heretic-Uncensored-Thinking-GGUF";

async fn setup() -> (Rig, FakeHub) {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let hub = FakeHub::start().await;
    hub.json(&format!("/api/models/{ID}"), 200, serde_json::from_str(REPO_JSON).unwrap());
    let token = r.lm.dirs.config.join("hf.secret");
    Arc::get_mut(&mut r.lm).unwrap().hub = Hub::for_test(hub.base(), token);
    (r, hub)
}

#[tokio::test]
async fn adding_looks_the_repository_up_and_keeps_the_file_recommended_for_this_machine() {
    let (r, _hub) = setup().await;
    assert!(r.lm.picks().is_empty(), "the list is the owner's and starts empty");
    r.lm.pick_add(ID, None, "  to try  ").await.unwrap();
    let picks = r.lm.picks();
    assert_eq!(picks.len(), 1);
    assert_eq!((picks[0].repo.as_str(), picks[0].note.as_str(), picks[0].license.as_deref()), (ID, "to try", Some("apache-2.0")));
    assert_eq!(picks[0].files.len(), 1);
    assert!(picks[0].files[0].file.ends_with("Q8_0.gguf") && picks[0].files[0].size_mb == 8307, "{:?}", picks[0].files);
    let on_disk = std::fs::read_to_string(r.lm.dirs.config.join("models/picks.json")).unwrap();
    assert!(on_disk.contains("schemaVersion") && on_disk.contains(ID));
    // Twice is refused; a name that is not on the Hub is refused; a file the repository does not have too.
    assert!(matches!(r.lm.pick_add(ID, None, "").await, Err(Refusal::Conflict(m)) if m.contains("already in your list")));
    assert!(matches!(r.lm.pick_add("nope/none", None, "").await, Err(Refusal::Missing(_))));
    assert!(matches!(r.lm.pick_add("../x", None, "").await, Err(Refusal::Invalid(_))));
    r.lm.pick_remove(ID).unwrap();
    assert!(matches!(r.lm.pick_add(ID, Some("nothing.gguf"), "").await, Err(Refusal::Missing(m)) if m.contains("no file nothing.gguf")));
    r.lm.pick_add(ID, Some("Qwen3-VL-8B-GLM-4.7-Flash-Heretic-Uncensored-Thinking.Q4_K_M.gguf"), "").await.unwrap();
    assert!(r.lm.picks()[0].files[0].file.ends_with("Q4_K_M.gguf"), "the file the owner chose");
}

#[tokio::test]
async fn a_note_is_edited_a_pick_removed_and_the_note_has_a_limit() {
    let (r, _hub) = setup().await;
    r.lm.pick_add(ID, None, "a").await.unwrap();
    r.lm.pick_note(ID, "for the coding agent").unwrap();
    assert_eq!(r.lm.picks()[0].note, "for the coding agent");
    assert!(matches!(r.lm.pick_note(ID, &"x".repeat(501)), Err(Refusal::Invalid(_))));
    assert!(matches!(r.lm.pick_note("a/b", "x"), Err(Refusal::Missing(_))));
    r.lm.pick_remove(ID).unwrap();
    assert!(r.lm.picks().is_empty());
    assert!(matches!(r.lm.pick_remove(ID), Err(Refusal::Missing(_))));
}

#[tokio::test]
async fn the_view_gives_fit_per_file_and_no_speed_and_asks_the_hub_for_nothing() {
    let (r, hub) = setup().await;
    r.lm.pick_add(ID, None, "").await.unwrap();
    let asked = hub.seen().len();
    let v = r.lm.picks_view(false).await;
    assert_eq!(hub.seen().len(), asked, "the list is read from the owner's file: nothing is fetched in the background");
    let f = &v["picks"][0]["files"][0];
    assert_eq!((f["placement"]["class"].clone(), f["measured"].clone(), f["downloaded"].clone()), (json!("oneCard"), Value::Null, json!(false)), "{v}");
    assert!(v["picks"][0]["licenseWarnings"].as_array().unwrap().is_empty());
    assert!(!v.to_string().contains("tok/s"), "no speed claim is shown");
}

#[tokio::test]
async fn the_suggestions_fill_an_empty_list_once_and_never_overwrite_a_note() {
    let (r, _hub) = setup().await;
    assert_eq!(r.lm.pick_seed().unwrap(), 11);
    assert_eq!(r.lm.picks().len(), 11);
    assert_eq!(r.lm.pick_seed().unwrap(), 0, "again adds nothing");
    let first = seed()[0].repo.clone();
    r.lm.pick_note(&first, "mine").unwrap();
    r.lm.pick_remove(&seed()[1].repo).unwrap();
    assert_eq!(r.lm.pick_seed().unwrap(), 1, "only the removed one comes back");
    assert_eq!(r.lm.picks().iter().find(|p| p.repo == first).unwrap().note, "mine");
    // Each suggestion shows where its files fit on this 12 GB card.
    let v = r.lm.picks_view(false).await;
    let g = v["picks"].as_array().unwrap().iter().find(|p| p["repo"].as_str().unwrap().contains("26B-A4B-it-ultra-uncensored-heretic-i1")).unwrap();
    assert_eq!(g["sparse"], true);
    let classes: Vec<&str> = g["files"].as_array().unwrap().iter().map(|f| f["placement"]["class"].as_str().unwrap()).collect();
    assert_eq!(classes, vec!["oneCard", "offload"], "the 24 GB file is with offload on one card, and a sparse model may use RAM");
}

#[tokio::test]
async fn a_damaged_file_is_an_empty_list_not_a_crash() {
    let (r, _hub) = setup().await;
    std::fs::create_dir_all(r.lm.dirs.config.join("models")).unwrap();
    std::fs::write(r.lm.dirs.config.join("models/picks.json"), "{ nope").unwrap();
    assert!(r.lm.picks().is_empty());
    r.lm.pick_add(ID, None, "").await.unwrap();
    assert_eq!(r.lm.picks().len(), 1);
}
