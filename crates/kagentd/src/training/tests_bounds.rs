//! Bounded reading and a Start that does not block (training.md sections 18.3 and 18.4): the scan reads only the files it chooses, a
//! dataset is at most 64 files and a `.json` at most 16 MB, and Start makes the run and holds the slot before it reads anything; a failure
//! of that reading ends the run with its refusal.

use std::path::Path;

use super::code_source::scan;
use super::datasets::inspect;
use super::sources_config::{CodeFolder, RunDataset};
use super::tests::{local_teacher, rig_with, Scripted};
use super::tests_generate::answer;
use super::types::tests::test_config;
use super::types::{BudgetConfig, RunConfig, RunState, Stage};
use crate::local_models::pull::Refusal;

fn git(dir: &Path, sub: &str, args: &[&str]) {
    let out = kagent_core::gitsafe::command(dir, sub, args).unwrap().env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(out.status.success(), "git {sub} failed");
}

/// A repository with `clean` usable files and `bad` files that hold a fake key (built at run time).
fn repo(clean: u32, bad: u32) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("src")).unwrap();
    let key = format!("sk-{}", "q7w8e9r0".repeat(3));
    for i in 0..clean {
        std::fs::write(d.path().join(format!("src/m{i}.rs")), format!("pub fn f{i}() -> u32 {{ {i} }}\n")).unwrap();
    }
    for i in 0..bad {
        std::fs::write(d.path().join(format!("src/k{i}.rs")), format!("const K: &str = \"{key}\";\n")).unwrap();
    }
    git(d.path(), "init", &["-q"]);
    git(d.path(), "add", &["--", "src"]);
    d
}

#[test]
fn the_scan_reads_only_the_files_it_chose_and_a_refused_one_is_replaced_by_the_next() {
    let d = repo(205, 3);
    let s = scan(d.path().to_str().unwrap(), 64, 7).unwrap();
    assert_eq!((s.tracked, s.files.len(), s.excerpts.len()), (208, 200, 200), "200 usable files even when some were refused");
    assert_eq!(s.not_read + s.left_out.secret, 8, "every file is either used, refused or not read");
    assert!(s.not_read >= 5, "the scan stopped reading once it had 200: {} not read", s.not_read);
    let again = scan(d.path().to_str().unwrap(), 64, 7).unwrap();
    assert_eq!(again.files, s.files, "the run's seed decides which files");
}

#[test]
fn a_dataset_is_at_most_64_files_and_a_json_file_at_most_16_mb() {
    let d = tempfile::tempdir().unwrap();
    let row = "{\"instruction\": \"Write fn one() -> u32 that returns the number one.\", \"solution\": \"pub fn one() -> u32 { 1 }\"}\n";
    for i in 0..65 {
        std::fs::write(d.path().join(format!("p{i:02}.jsonl")), row).unwrap();
    }
    let shown = d.path().display().to_string();
    assert_eq!(inspect(&shown, None).unwrap_err(), format!("the dataset {shown} holds more than 64 data files: join them into fewer .jsonl files"));
    let e = tempfile::tempdir().unwrap();
    let big = e.path().join("big.json");
    let f = std::fs::File::create(&big).unwrap();
    f.set_len(16 * 1024 * 1024 + 1).unwrap();
    assert_eq!(inspect(big.to_str().unwrap(), None).unwrap_err(), "big.json is above 16 MB: a .json file is read whole, so give it as .jsonl");
}

fn code_run(folder: &str) -> RunConfig {
    RunConfig {
        sources: vec!["taxonomy".into(), "code".into()],
        code: vec![CodeFolder { folder: folder.into(), send_to_teacher: None }],
        code_share: 20,
        teacher: "p::local".into(),
        budget: BudgetConfig { samples: 10, max_usd: None, max_requests: Some(40), requests_per_minute: 600, concurrency: 1 },
        ..test_config()
    }
}

#[tokio::test]
async fn start_holds_the_slot_before_it_reads_and_a_failed_reading_ends_the_run_with_its_refusal() {
    let r = rig_with(Scripted::new(|_, _| Ok(answer(0, None))), local_teacher());
    *r.t.stop_after.lock().unwrap() = Some(Stage::Generating);
    let d = repo(0, 2);
    let folder = std::fs::canonicalize(d.path()).unwrap().display().to_string();
    let s = r.t.start(code_run(&folder)).unwrap();
    assert_eq!(s.state, RunState::Preparing, "Start answers before the scan");
    assert!(matches!(r.t.start(code_run(&folder)), Err(Refusal::Conflict(_))), "the slot is held while the run is prepared");
    r.t.wait_idle().await;
    let st = r.t.state(&s.id).unwrap();
    assert_eq!((st.state, st.stage), (RunState::Failed, None));
    assert_eq!(st.error.as_deref(), Some(format!("no file of {folder} can be used: 2 tracked .rs files, all left out (secret 2)").as_str()));
    assert_eq!(r.teacher.count(), 0, "nothing was asked");
    let err = r.t.resume(&s.id, None).unwrap_err();
    assert!(matches!(&err, Refusal::Conflict(m) if m == "this run's sources were never prepared: start a new run"), "{err:?}");
    let dataset = RunConfig { sources: vec!["taxonomy".into(), "dataset".into()], datasets: vec![RunDataset { id: "ds-0000abcd".into(), max: 5 }], ..test_config() };
    assert!(matches!(r.t.start(dataset), Err(Refusal::Invalid(m)) if m == "no dataset ds-0000abcd: add it first"), "a missing dataset is still refused before the run is made");
}

#[test]
fn a_file_whose_path_holds_a_secret_is_left_out() {
    let d = repo(1, 0);
    let named = format!("src/sk-{}.rs", "q7w8e9r0".repeat(3));
    std::fs::write(d.path().join(&named), "pub fn g() {}\n").unwrap();
    git(d.path(), "add", &["--", &named]);
    let s = scan(d.path().to_str().unwrap(), 64, 1).unwrap();
    assert_eq!((s.files.len(), s.left_out.secret), (1, 1), "the path would go into the prompt: the file is left out");
}
