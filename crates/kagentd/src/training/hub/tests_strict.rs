//! Hub data runs only inside the strict sandbox (datasets.md section 8, security work): the Parquet reader and the validator of a run that
//! holds a Hub dataset ask `sandbox::strict` first; under the unshare fallback the item waits and the run pauses, and no program starts.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::items::ItemState;
use super::tests_download::{fx, fx_bare, req, rows_jsonl, Fx};
use super::tests_prepare::{env, parquet_item, wait_ds, with_fake, with_fake_on};
use super::types::Source;
use crate::training::driver::StageEnd;
use crate::training::rust_check::{Env, Toolchain};
use crate::training::sandbox::{Mechanism, Probe, NEEDS_BWRAP};
use crate::training::sources_config::RunDataset;
use crate::training::types::{Cell, RunConfig, Sample};
use crate::training::Live;

/// A reader that leaves `marker` when it starts and writes three good rows.
fn marking_reader(dir: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let marker = dir.join("reader-ran");
    let program = dir.join("reader");
    let row = |n: u32| json!({"i": format!("Write fn add_{n}(a: u32) -> u32 that adds {n} to its argument."), "s": format!("pub fn add_{n}(a: u32) -> u32 {{ a + {n} }}")}).to_string();
    kagent_core::testkit::write_program(&program, format!("#!/bin/sh\ntouch '{}'\nprintf '%s\\n' '{}' '{}' '{}' > \"$1/out.jsonl\"\n", marker.display(), row(1), row(2), row(3)));
    (program, marker)
}

#[tokio::test]
async fn parquet_is_read_only_under_bwrap_and_the_reader_never_starts_under_unshare() {
    let f = fx_bare(Some(500_000)).await;
    env(&f, true);
    let d = tempfile::tempdir().unwrap();
    let (program, marker) = marking_reader(d.path());
    let (ds, jobs) = with_fake_on(&f, program.clone(), Mechanism::Unshare);
    let key = parquet_item(&ds).await;
    let waiting = wait_ds(&ds, &key, ItemState::NeedsPrepare).await;
    assert_eq!(waiting.error.as_deref(), Some(NEEDS_BWRAP));
    assert!(jobs.lock().unwrap().is_empty() && !marker.exists(), "the reader never started");
    // The same dataset where bwrap works: it is read.
    let f = fx_bare(Some(500_000)).await;
    env(&f, true);
    let (ds, _) = with_fake(&f, program);
    let key = parquet_item(&ds).await;
    let done = wait_ds(&ds, &key, ItemState::Ready).await;
    assert_eq!(done.rows, Some(3));
    assert!(marker.exists());
}

fn sample() -> Sample {
    Sample { id: "s00001".into(), cell: Cell { index: 1, concept: "c".into(), task_type: "implement".into(), difficulty: "easy".into(), domain: "d".into(), heldout: false }, instruction: "Write fn add_1(a: u32) -> u32 that adds 1.".into(), solution: "pub fn add_1(a: u32) -> u32 { a + 1 }".into(), explanation: String::new(), tests: String::new(), hash: "h1".into(), source: "dataset:x".into() }
}

/// A ready Hub dataset and a run that takes it, as Start leaves it, with one sample to validate.
async fn hub_run(f: &Fx) -> (String, String) {
    f.serve(&rows_jsonl(12), &f.parquet);
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    let done = f.wait_state(&item.key, ItemState::Ready).await;
    let dataset = done.dataset_id.unwrap();
    let c = RunConfig { sources: vec!["taxonomy".into(), "dataset".into()], datasets: vec![RunDataset { id: dataset.clone(), max: 100 }], ..crate::training::types::tests::test_config() };
    let t = &f.t.t;
    let lines = t.prepare_datasets(&c).unwrap();
    assert_eq!(lines[0]["hub"], true, "the run's own record says Hub data");
    let st = t.store.create(&c).unwrap();
    crate::training::store::write_atomic(&t.store.file(&st.id, "sources.json"), &json!({"code": [], "datasets": lines}).to_string()).unwrap();
    t.store.append(&st.id, "samples.jsonl", &sample()).unwrap();
    (st.id, dataset)
}

#[tokio::test]
async fn a_run_with_hub_rows_is_validated_only_in_the_strict_sandbox() {
    let f = fx().await;
    let (id, _) = hub_run(&f).await;
    let d = tempfile::tempdir().unwrap();
    let marker = d.path().join("cargo-ran");
    let cargo = d.path().join("bin/cargo");
    std::fs::create_dir_all(d.path().join("bin")).unwrap(); // not a program
    kagent_core::testkit::write_program(&cargo, format!("#!/bin/sh\ntouch '{}'\nexit 0\n", marker.display()));
    let probe = Probe { mechanism: Some(Mechanism::Unshare), scope: false, tried: Vec::new(), missing: None };
    let toolchain = Ok(Toolchain { cargo, sysroot: d.path().to_path_buf(), has_clippy: false });
    *f.t.t.validator.lock().unwrap() = Some(Arc::new(Env { probe, toolchain, require_clippy: false, compile: Duration::from_secs(5), test: Duration::from_secs(5), memory_mb: 512, tasks_max: 64, root: f.t.t.store.root.clone() }));
    let live = Arc::new(Live { id: id.clone(), halt: Default::default(), kill: Default::default(), why: Default::default(), cancelled: Default::default(), by: None });
    match crate::training::validate::run(&f.t.t, &live, &id).await {
        StageEnd::Pause(p) => assert_eq!((p.kind.as_str(), p.message.as_str()), ("sandbox", NEEDS_BWRAP)),
        _ => panic!("a run with Hub rows must pause under the unshare fallback"),
    }
    assert!(!marker.exists(), "no sample was compiled");
    assert!(f.t.t.store.read_lines::<serde_json::Value>(&id, "verdicts.jsonl").is_empty());
}

#[tokio::test]
async fn hub_data_is_known_by_its_origin_and_by_its_place() {
    let f = fx().await;
    let (id, dataset) = hub_run(&f).await;
    let t = &f.t.t;
    assert!(crate::training::validate::holds_hub_data(t, &id));
    let hub = t.datasets_list().into_iter().find(|d| d.id == dataset).unwrap();
    assert!(hub.is_hub_data());
    // The owner adds the same rows again by hand: recorded as a dataset on disk, still Hub data by its place.
    let again = t.add_dataset(&hub.path, Some("MIT")).unwrap();
    assert_eq!((again.origin.as_str(), again.hub.is_none()), ("disk", true));
    assert!(again.is_hub_data(), "a dataset in a Hub item's folder is Hub data");
    // A dataset of the owner's own elsewhere is not.
    let own = tempfile::tempdir().unwrap();
    std::fs::write(own.path().join("train.jsonl"), rows_jsonl(5)).unwrap();
    let mine = t.add_dataset(&own.path().display().to_string(), Some("MIT")).unwrap();
    assert!(!mine.is_hub_data());
}
