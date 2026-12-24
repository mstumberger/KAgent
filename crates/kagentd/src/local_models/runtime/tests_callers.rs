//! Condition 1 of 13F.12, S3 of the second review: only the owner's apply creates a download of the group `llama`. The walk reads every
//! file built into the daemon (found through its `mod` declarations, as `tests_reach.rs` does) and finds every function that calls
//! `start_url_download`, whatever it passes as the group: `GROUP`, `runtime::GROUP`, a string, or a constant of its own in a new file.
//! Any caller but the apply and OCR's own installer (group `ocr`, its own constant) fails.

use std::path::{Path, PathBuf};

use crate::local_models::tests_reach::src::{functions, mask, production_files, strip_test, uses};

/// The name of every function of `code` that calls the downloader.
fn callers(code: &str) -> Vec<String> {
    callers_of(code, "start_url_download(")
}

/// The name of every function of `code` that calls `call`.
fn callers_of(code: &str, call: &str) -> Vec<String> {
    functions(&strip_test(&mask(code))).into_iter().filter(|(_, body)| uses(body, call)).map(|(name, _)| name).collect()
}

fn files() -> (PathBuf, Vec<PathBuf>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = production_files(&root.join("main.rs"));
    (root, files)
}

#[test]
fn the_only_callers_of_the_download_are_the_owners_apply_and_ocrs_own_group() {
    let (root, files) = files();
    assert!(files.len() > 300 && files.iter().any(|f| f.ends_with("local_models/runtime/apply.rs")), "the walk follows the modules: {}", files.len());
    let mut found = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap().display().to_string();
        let text = std::fs::read_to_string(f).unwrap();
        for name in callers(&text) {
            found.push((rel.clone(), name, text.clone()));
        }
    }
    assert!(!found.is_empty());
    for (rel, name, text) in &found {
        match rel.as_str() {
            "local_models/runtime/apply.rs" => assert_eq!(name, "setup_apply", "only the apply of the setup starts the group's downloads, not {name}"),
            "ocr/install.rs" => {
                assert!(text.contains("pub const GROUP: &str = \"ocr\";"), "OCR's downloads are its own group");
                assert!(!text.contains("runtime::GROUP") && !text.contains("\"llama\""), "{rel} names the llama group");
            }
            other => panic!("{other}: {name} calls start_url_download: only the owner's apply may start a download of the group llama (and OCR its own)"),
        }
    }
    assert!(found.iter().any(|(r, n, _)| r == "local_models/runtime/apply.rs" && n == "setup_apply"), "the apply is found by the walk");
    // No other file names the group as a string constant of its own.
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap().display().to_string();
        if rel == "local_models/runtime/mod.rs" {
            continue;
        }
        let text = std::fs::read_to_string(f).unwrap();
        assert!(!text.contains("&str = \"llama\""), "{rel} makes a group `llama` of its own");
    }
    // A dataset's files (datasets.md section 11): only the start of the datasets feature queues them, and only with its own group; the
    // common body of the pinned downloads is called by the two pinned starts alone.
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap().display().to_string();
        let text = std::fs::read_to_string(f).unwrap();
        for name in callers_of(&text, "start_dataset_download(") {
            assert!(rel == "training/hub/download.rs" && name == "start_files", "{rel}: {name} starts a dataset download: only training/hub/download.rs start_files may");
        }
        for name in callers_of(&text, "queue_pinned(") {
            assert!(rel == "local_models/download_url.rs" && (name == "start_url_download" || name == "start_dataset_download"), "{rel}: {name} queues a pinned download past its start");
        }
        if rel != "local_models/download_url.rs" {
            assert!(!strip_test(&mask(&text)).contains("DATASET_GROUP") || rel == "local_models/download_run.rs" || rel.starts_with("training/hub/"), "{rel} names the dataset group");
            assert!(!text.contains("&str = \"training-dataset\""), "{rel} makes a group `training-dataset` of its own");
        }
    }
}

#[test]
fn the_walk_sees_a_new_caller_however_it_names_the_group() {
    assert_eq!(callers("async fn a(lm: L) { lm.start_url_download(runtime::GROUP, &n, &u, d, 1, \"x\").await }"), ["a"]);
    assert_eq!(callers("fn b(lm: L) { lm.start_url_download(\"llama\", &n, &u, d, 1, \"x\") }"), ["b"]);
    assert_eq!(callers("const GROUP: &str = \"llama\";\nfn c(lm: L) { lm.start_url_download(GROUP, &n) }"), ["c"]);
    assert!(callers("// lm.start_url_download(GROUP)\nfn d() { let s = \"start_url_download(\"; }\n#[cfg(test)]\nfn t(lm: L) { lm.start_url_download(GROUP) }").is_empty());
}
