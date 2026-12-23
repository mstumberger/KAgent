//! KAgent writes under `kagent/` and never removes another program's file (`models-folder.md` section 4), against temporary folders.

use std::path::{Path, PathBuf};

use super::library::{dest_path, Source};
use super::pull::Refusal;
use super::tests::rig;

const TINY: &[u8] = include_bytes!("fixtures/tiny.gguf");

fn put(root: &Path, rel: &str) -> PathBuf {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, TINY).unwrap();
    p
}

fn source_of(r: &super::tests::Rig, p: &Path) -> Option<Source> {
    r.lm.found().into_iter().find(|f| f.path == p).map(|f| f.source)
}

#[tokio::test]
async fn a_foreign_gguf_is_used_in_place_and_cannot_be_removed() {
    let r = rig(None, 64000).await;
    let root = r.lm.models_root_to_write().unwrap().path().to_path_buf();
    let foreign = put(&root, "unsloth/Repo-GGUF/m-Q4.gguf");
    let own = put(&root, "kagent/hf/au/re/own.gguf");
    assert_eq!((source_of(&r, &foreign), source_of(&r, &own)), (Some(Source::Foreign), Some(Source::Downloaded)));
    // It is shown, with whose it is.
    let v = r.lm.library_view(false).await;
    let row = v["files"].as_array().unwrap().iter().find(|f| f["name"] == "m-Q4.gguf").unwrap();
    assert_eq!((row["source"].as_str(), row["belongsTo"].as_str()), (Some("foreign"), Some("unsloth")));
    // It is never removed, whatever size the page showed.
    match r.lm.delete_file(&foreign.to_string_lossy(), 0).await {
        Err(Refusal::Invalid(m)) => assert!(m.contains("belongs to another program"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert!(foreign.exists());
    // KAgent's own is; the folders it made go with it, and only those under kagent/.
    r.lm.delete_file(&own.to_string_lossy(), 0).await.unwrap();
    assert!(!own.exists() && !root.join("kagent/hf/au").exists() && root.join("kagent").is_dir());
    assert!(foreign.exists() && root.join("unsloth/Repo-GGUF").is_dir(), "another program's folders stay");
}

#[tokio::test]
async fn an_old_layout_download_recorded_in_shards_is_kagents_and_waits_for_the_move() {
    let r = rig(None, 64000).await;
    let root = r.lm.models_root_to_write().unwrap().path().to_path_buf();
    let old = put(&root, "au/Repo-GGUF/old-Q4.gguf");
    assert_eq!(source_of(&r, &old), Some(Source::Foreign), "the place alone says nothing");
    r.lm.record_checked(&old, "ab12");
    // KAgent's own record says it made it: then it is not in the folder's layout, and it is not loaded until the Move brings it under
    // kagent/ (models-folder.md section 4).
    assert_eq!(source_of(&r, &old), None, "not offered to the router");
    assert_eq!(r.lm.library_view(false).await["notInLayout"], serde_json::json!([old]));
    // The same name with other content (another program replaced it) is not KAgent's any more.
    std::fs::write(&old, [TINY, b"more"].concat()).unwrap();
    assert_eq!(source_of(&r, &old), Some(Source::Foreign));
    std::fs::write(&old, TINY).unwrap();
    r.lm.record_checked(&old, "ab12");
    r.lm.delete_file(&old.to_string_lossy(), 0).await.unwrap();
    assert!(!old.exists());
    assert!(root.join("au/Repo-GGUF").is_dir(), "an empty folder outside kagent/ is left alone");
}

#[tokio::test]
async fn a_trained_model_of_the_old_layout_is_kagents_by_its_own_file_and_waits_for_the_move() {
    let r = rig(None, 64000).await;
    let root = r.lm.models_root_to_write().unwrap().path().to_path_buf();
    let gguf = put(&root, "trained/x-v1/x-v1.gguf");
    assert_eq!(source_of(&r, &gguf), Some(Source::Foreign));
    std::fs::write(root.join("trained/x-v1/trained.json"), br#"{"name":"x","scores":null,"offered":false}"#).unwrap();
    assert_eq!(source_of(&r, &gguf), None, "KAgent's, outside kagent/: not loaded until the Move");
    assert_eq!(r.lm.library_view(false).await["notInLayout"], serde_json::json!([gguf]));
}

#[tokio::test]
async fn a_hub_author_named_trained_does_not_collide() {
    let r = rig(None, 64000).await;
    let root = r.lm.models_root_to_write().unwrap().path().to_path_buf();
    let d = dest_path(&root, "trained/Repo-GGUF", "x-Q4.gguf").unwrap();
    assert_eq!(d, root.join("kagent/hf/trained/Repo-GGUF/x-Q4.gguf"), "under hf/, never in kagent/trained");
    let speech = dest_path(&root, "speech/Repo-GGUF", "x-Q4.gguf").unwrap();
    assert_eq!(speech, root.join("kagent/hf/speech/Repo-GGUF/x-Q4.gguf"));
    put(&root, "kagent/hf/trained/Repo-GGUF/x-Q4.gguf");
    put(&root, "kagent/stray/z.gguf");
    let names: Vec<_> = r.lm.found().into_iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, vec!["x-Q4.gguf"], "a folder of kagent/ that is not one of its three is read as nothing");
}

#[tokio::test]
async fn nothing_is_written_outside_kagent_by_the_guard_even_for_the_default_folder() {
    let r = rig(None, 64000).await;
    let root = r.lm.models_root_to_write().unwrap();
    let foreign = put(root.path(), "comfyui/x.gguf");
    assert!(root.destination(&foreign).unwrap_err().to_string().contains("KAgent writes only under"));
    assert!(root.destination(&root.path().join("kagent/hf/a/b/c.gguf")).is_ok());
}
