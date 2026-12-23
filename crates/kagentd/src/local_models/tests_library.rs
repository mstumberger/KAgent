//! The library on disk against a temporary folder (local-models.md section 9): the folder and its free
//! space, files with their headers, Add from disk, and what a damaged file does to the list.

use std::path::Path;

use serde_json::{json, Value};

use super::tests::{gpu, rig, Rig};

const TINY: &[u8] = include_bytes!("fixtures/tiny.gguf");

fn put(dir: &Path, rel: &str, bytes: &[u8]) -> std::path::PathBuf {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, bytes).unwrap();
    p
}

fn home(r: &Rig) -> std::path::PathBuf {
    r.lm.dirs.home.clone().map(Into::into).unwrap()
}

fn file<'a>(v: &'a Value, name: &str) -> &'a Value {
    v["files"].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap_or_else(|| panic!("{name} not in {v}"))
}

#[tokio::test]
async fn the_folder_is_models_in_the_home_until_the_setting_says_otherwise() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let v = r.lm.view().await;
    assert_eq!(v["modelsDir"]["path"], json!(home(&r).join("models")));
    assert_eq!((v["modelsDir"]["isDefault"].clone(), v["modelsDir"]["exists"].clone(), v["modelsDir"]["freeMb"].clone()), (json!(true), json!(false), json!(500_000)), "nothing is created before a download");
    r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": "~/ai/models"}));
    let v = r.lm.view().await;
    assert_eq!((v["modelsDir"]["path"].clone(), v["modelsDir"]["isDefault"].clone()), (json!(home(&r).join("ai/models")), json!(false)));
    assert!(!home(&r).join("models").exists(), "reading the view creates no folder");
}

#[tokio::test]
async fn a_downloaded_file_is_listed_with_its_header_placement_and_roles() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let dir = home(&r).join("models/kagent/hf");
    put(&dir, "TitleOS/Tiny-GGUF/tiny-q4.gguf", TINY);
    put(&dir, "TitleOS/Tiny-GGUF/tiny.mmproj-f16.gguf", TINY);
    let v = r.lm.library_view(false).await;
    assert_eq!(v["files"].as_array().unwrap().len(), 1, "the projector is not a model: {v}");
    let f = file(&v, "tiny-q4.gguf");
    assert_eq!((f["source"].clone(), f["hasProjector"].clone(), f["roles"].clone()), (json!("downloaded"), json!(true), json!(["chat", "vision"])));
    let h = &f["header"];
    assert_eq!((h["architecture"].clone(), h["quantisation"].clone(), h["contextLength"].clone(), h["expertCount"].clone(), h["parameters"].clone()), (json!("qwen3moe"), json!("Q4_K_M"), json!(32768), json!(128), json!(30_532_122_624u64)));
    assert_eq!((f["sizeLabel"].clone(), f["sparse"].clone(), f["placement"]["class"].clone()), (json!("30B-A3B"), json!(true), json!("oneCard")), "a 527-byte file fits");
    assert!(f["headerError"].is_null());
}

#[tokio::test]
async fn a_damaged_or_foreign_file_is_listed_with_the_reason_and_the_rest_is_unharmed() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let dir = home(&r).join("models");
    put(&dir, "a/b/good.gguf", TINY);
    put(&dir, "a/b/cut.gguf", &TINY[..30]);
    put(&dir, "a/b/zip.gguf", b"PK\x03\x04 this is a zip");
    let v = r.lm.library_view(false).await;
    assert_eq!(v["files"].as_array().unwrap().len(), 3);
    assert!(file(&v, "good.gguf")["header"].is_object());
    assert!(file(&v, "cut.gguf")["headerError"].as_str().unwrap().contains("ends before its header"), "{v}");
    assert!(file(&v, "zip.gguf")["headerError"].as_str().unwrap().contains("not a GGUF file"));
    assert!(file(&v, "zip.gguf")["header"].is_null());
}

#[tokio::test]
async fn add_from_disk_lists_a_file_or_a_folder_and_forgetting_keeps_the_file() {
    let r = rig(gpu(12288, 12000), 64000).await;
    // Only a path inside the models folder is added (models-folder.md section 3): a folder deeper than the folder's own scan.
    let other = r.lm.models_dir().join("a/b/c");
    let one = put(&other, "x/one.gguf", TINY);
    put(&other, "x/two.gguf", TINY);
    assert_eq!(r.lm.add_from_disk(one.to_str().unwrap()), Ok(1));
    assert_eq!(r.lm.add_from_disk(other.to_str().unwrap()), Ok(2), "a folder");
    assert_eq!(r.lm.add_from_disk(one.to_str().unwrap()), Ok(1), "adding twice is harmless");
    let v = r.lm.library_view(false).await;
    assert_eq!(v["files"].as_array().unwrap().len(), 2, "one and two, each once: {v}");
    assert_eq!(file(&v, "one.gguf")["source"], "disk");
    assert_eq!(v["added"].as_array().unwrap().len(), 2);

    // Refusals say why.
    let note = put(&other, "notes.txt", b"x");
    assert!(r.lm.add_from_disk(note.to_str().unwrap()).unwrap_err().contains("not a .gguf file"));
    assert!(r.lm.add_from_disk("relative/m.gguf").unwrap_err().contains("not an absolute path"));
    assert!(r.lm.add_from_disk("/definitely/not/here.gguf").unwrap_err().contains("does not exist"));
    let empty = r.lm.models_dir().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    assert!(r.lm.add_from_disk(empty.to_str().unwrap()).unwrap_err().contains("no .gguf file"));
    let outside = tempfile::tempdir().unwrap();
    let far = put(outside.path(), "far.gguf", TINY);
    assert!(r.lm.add_from_disk(far.to_str().unwrap()).unwrap_err().contains("only files inside the models folder"), "outside the models folder");

    r.lm.forget_from_disk(one.to_str().unwrap()).unwrap();
    r.lm.forget_from_disk(other.to_str().unwrap()).unwrap();
    assert!(r.lm.forget_from_disk(other.to_str().unwrap()).is_err());
    assert!(one.exists(), "the file is not touched");
    assert!(r.lm.library_view(false).await["files"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_big_file_is_placed_by_the_cards_and_the_owners_switch() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let dir = home(&r).join("models");
    // A sparse file that is 30 GB on paper (a sparse file on disk, no space used).
    let p = put(&dir, "a/b/big.gguf", TINY);
    let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
    f.set_len(30 * 1024 * 1024 * 1024).unwrap();
    let v = r.lm.library_view(false).await;
    let big = file(&v, "big.gguf");
    assert_eq!(big["sizeMb"], 30 * 1024);
    assert_eq!(big["sparse"], true, "the header has 128 experts");
    assert_eq!(big["placement"]["class"], "offload", "a sparse model may use RAM without asking");
    assert!(big["placement"]["ramMb"].as_u64().unwrap() > 20_000);
}
