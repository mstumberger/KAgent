//! The rows of a downloaded dataset (datasets.md sections 7 and 8, security work): mapped, cleaned and bounded, then registered by the
//! registry's own checks. The Parquet reader is a fake program here (`write_program`); the real pyarrow run is on the owner's checklist.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::items::ItemState;
use super::parquet::{self, Helper, NO_ENV, NO_PYARROW};
use super::prepare::{json_file, Caps, Tally};
use super::tests_download::{fx, fx_bare, req, rows_jsonl, Fx, PARQUET};
use super::types::{Mapping, Source};
use super::HubDatasets;
use crate::local_models::hub::Hub;
use crate::training::sandbox::{self, Job, Mechanism, Output, Probe};

fn mapping() -> Mapping {
    Mapping { instruction: "q".into(), solution: "a".into(), tests: Some("t".into()), explanation: None }
}

/// A folder with `rows/`, the input written at `raw/<name>`, read into rows with `caps`.
fn read(name: &str, body: &[u8], caps: Caps) -> (tempfile::TempDir, Vec<Value>, Tally) {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("rows")).unwrap(); // not a program
    std::fs::create_dir_all(d.path().join("raw")).unwrap(); // not a program
    let input = d.path().join("raw").join(name);
    std::fs::write(&input, body).unwrap();
    let mut t = Tally::default();
    json_file(std::fs::File::open(&input).unwrap(), d.path(), name, name.ends_with(".json"), &mapping(), &mut t, caps).unwrap();
    let out = std::fs::read_to_string(d.path().join("rows").join(format!("{}.jsonl", name.rsplit_once('.').unwrap().0))).unwrap();
    let rows = out.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    (d, rows, t)
}

pub(super) fn line(v: Value) -> String {
    v.to_string() + "\n"
}

async fn wait(f: &Fx, key: &str, want: ItemState) -> super::items::HubItem {
    f.wait_state(key, want).await
}

#[tokio::test]
async fn jsonl_rows_are_mapped_cleaned_and_registered() {
    let f = fx().await;
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    let done = wait(&f, &item.key, ItemState::Ready).await;
    assert_eq!((done.rows, done.dropped, done.note.clone()), (Some(3), Some(0), None));
    let d = f.t.t.datasets_list().into_iter().find(|d| Some(&d.id) == done.dataset_id.as_ref()).unwrap();
    assert_eq!((d.origin.as_str(), d.hub.as_ref().unwrap().repo.as_str(), d.rows), ("hub", "acme/tiny", 3));
    assert_eq!(d.hub.as_ref().unwrap().key, item.key);
    let rows = std::fs::read_to_string(f.folder("repo").join("rows/data__train.jsonl")).unwrap();
    assert_eq!(rows.lines().count(), 3);
    assert!(rows.lines().all(|l| serde_json::from_str::<Value>(l).unwrap().as_object().unwrap().keys().all(|k| k == "instruction" || k == "solution")));
}

#[test]
fn a_json_array_file_is_read() {
    let body = json!([{"q": "one", "a": "1"}, {"q": "two", "a": "2", "t": "tests"}]).to_string();
    let (_d, rows, t) = read("train.json", body.as_bytes(), Caps::default());
    assert_eq!(rows, vec![json!({"instruction": "one", "solution": "1"}), json!({"instruction": "two", "solution": "2", "tests": "tests"})]);
    assert_eq!((t.written, t.dropped), (2, 0));
}

#[test]
fn a_mapped_cell_that_is_not_a_string_drops_the_row() {
    let body = [line(json!({"q": 5, "a": "x"})), line(json!({"q": "x", "a": ["x"]})), line(json!({"q": "x"})), line(json!({"q": "x", "a": "y", "t": {"no": 1}})), line(json!({"q": "x", "a": "y", "t": null})), line(json!("not an object"))].concat();
    let (_d, rows, t) = read("train.jsonl", body.as_bytes(), Caps::default());
    assert_eq!(rows, vec![json!({"instruction": "x", "solution": "y"})], "an optional column that is null is left out");
    assert_eq!((t.written, t.dropped), (1, 5));
}

#[test]
fn control_and_bidi_characters_are_removed_in_rows() {
    let body = line(json!({"q": "a\u{0}b\u{1b}c\u{202e}d\u{2066}e\u{7f}\u{85}f", "a": "line one\n\tline two"}));
    let (_d, rows, _) = read("train.jsonl", body.as_bytes(), Caps::default());
    assert_eq!(rows, vec![json!({"instruction": "abcdef", "solution": "line one\n\tline two"})]);
}

#[test]
fn a_cell_above_256_kb_drops_the_row() {
    let big = "x".repeat(300 * 1024);
    let body = json!([{"q": big, "a": "y"}, {"q": "ok", "a": "y"}]).to_string();
    let (_d, rows, t) = read("train.json", body.as_bytes(), Caps::default());
    assert_eq!((rows.len(), t.dropped), (1, 1));
    let body = [line(json!({"q": big, "a": "y"})), line(json!({"q": "ok", "a": "y"}))].concat();
    let (_d, rows, t) = read("train.jsonl", body.as_bytes(), Caps::default());
    assert_eq!((rows.len(), t.dropped), (1, 1), "a line above 256 KB is not read");
}

#[test]
fn preparation_stops_at_200000_rows_and_says_so() {
    let one = line(json!({"q": "q", "a": "a"}));
    let body = one.repeat(200_005);
    let (_d, rows, t) = read("train.jsonl", body.as_bytes(), Caps::default());
    assert_eq!((rows.len(), t.written, t.stopped), (200_000, 200_000, true));
    assert_eq!(super::prepare::cut_words(t.written, t.cut.unwrap()), "prepared the first 200000 rows (cut at the row budget)");
    // The bytes cap, lowered for the test: whole rows only, then it stops.
    let written = json!({"instruction": "q", "solution": "a"}).to_string().len() as u64 + 1;
    let (_d, rows, t) = read("train.jsonl", one.repeat(100).as_bytes(), Caps { rows: 200_000, bytes: written * 10 + 5 });
    assert_eq!((rows.len(), t.stopped, t.cut), (10, true, Some(super::prepare::BYTE_BUDGET)));
}

#[tokio::test]
async fn no_usable_row_fails_the_item_with_the_registry_words() {
    let f = fx().await;
    let short = line(json!({"instruction": "too short", "solution": "x"})).repeat(3).into_bytes();
    f.serve(&short, &f.parquet);
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    let failed = wait(&f, &item.key, ItemState::Failed).await;
    assert!(failed.error.as_deref().unwrap().starts_with("no row of rows has an instruction and a solution"), "{:?}", failed.error);
    assert!(f.t.t.datasets_list().is_empty());
}

#[tokio::test]
async fn the_licence_comes_from_the_copied_card_or_file() {
    for (with_licence, from) in [(true, "file:LICENSE"), (false, "card")] {
        let f = fx().await;
        f.serve_with(&f.data, &f.parquet, with_licence);
        let id = f.preview().await;
        let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
        let done = wait(&f, &item.key, ItemState::Ready).await;
        let d = f.t.t.datasets_list().into_iter().find(|d| Some(&d.id) == done.dataset_id.as_ref()).unwrap();
        assert_eq!((d.licence.as_deref(), d.licence_from.as_deref()), (Some("MIT"), Some(from)));
    }
}

/// A training environment that looks ready, with or without pyarrow (files only; nothing is run from it).
pub(super) fn env(f: &Fx, pyarrow: bool) -> PathBuf {
    let env = f.t.t.env_dir();
    std::fs::create_dir_all(env.join("bin")).unwrap(); // not a program
    std::fs::write(env.join("ready.json"), "{}").unwrap();
    std::fs::write(env.join("bin/python"), "").unwrap();
    if pyarrow {
        std::fs::create_dir_all(env.join("lib/python3.12/site-packages/pyarrow")).unwrap(); // not a program
    }
    env
}

/// The datasets part with a fake sandbox: the probe names bwrap, and a job runs `program <work folder>` directly; each job is kept.
pub(super) fn with_fake(f: &Fx, program: PathBuf) -> (Arc<HubDatasets>, Arc<Mutex<Vec<Job>>>) {
    with_fake_on(f, program, Mechanism::Bwrap)
}

/// `with_fake` whose probe names `mechanism`.
pub(super) fn with_fake_on(f: &Fx, program: PathBuf, mechanism: Mechanism) -> (Arc<HubDatasets>, Arc<Mutex<Vec<Job>>>) {
    with_fake_caps(f, program, mechanism, Caps::default())
}

/// `with_fake_on` with the preparation's caps.
pub(super) fn with_fake_caps(f: &Fx, program: PathBuf, mechanism: Mechanism, caps: Caps) -> (Arc<HubDatasets>, Arc<Mutex<Vec<Job>>>) {
    let (ds, jobs, _) = with_fake_binds(f, program, mechanism, caps);
    (ds, jobs)
}

/// The read-only input files of each job, as the fake sandbox was given them.
pub(super) type Binds = Arc<Mutex<Vec<Vec<(PathBuf, String)>>>>;

/// `with_fake_caps` that also keeps each job's read-only binds.
pub(super) fn with_fake_binds(f: &Fx, program: PathBuf, mechanism: Mechanism, caps: Caps) -> (Arc<HubDatasets>, Arc<Mutex<Vec<Job>>>, Binds) {
    let jobs = Arc::new(Mutex::new(Vec::new()));
    let seen = jobs.clone();
    let binds: Binds = Arc::new(Mutex::new(Vec::new()));
    let bound = binds.clone();
    let helper = Helper {
        probe: Arc::new(move || Box::pin(async move { Probe { mechanism: Some(mechanism), scope: false, tried: Vec::new(), missing: None } })),
        run: Arc::new(move |_probe, job: Job, ro| {
            seen.lock().unwrap().push(job.clone());
            bound.lock().unwrap().push(ro);
            let program = program.clone();
            Box::pin(async move {
                let out = tokio::process::Command::new(&program).arg(&job.work).output().await.unwrap();
                Output { code: out.status.code(), stdout: String::from_utf8_lossy(&out.stdout).into(), stderr: String::from_utf8_lossy(&out.stderr).into(), timed_out: false, broken: None }
            })
        }),
    };
    let mut ds = HubDatasets::new(f.r.lm.clone(), Hub::viewer_for_test(f.viewer.base()), f.t.t.clone());
    Arc::get_mut(&mut ds).unwrap().helper = helper;
    Arc::get_mut(&mut ds).unwrap().caps = caps;
    ds.connect();
    (ds, jobs, binds)
}

pub(super) fn mapping_iso() -> Mapping {
    Mapping { instruction: "instruction".into(), solution: "solution".into(), tests: None, explanation: None }
}

pub(super) async fn parquet_item(ds: &Arc<HubDatasets>) -> String {
    let id = ds.preview("acme/tiny").await.unwrap().preview_id.clone();
    let mut r = req(&id, Source::Parquet, &[PARQUET]);
    r.mapping = mapping_iso();
    let item = ds.start_files(crate::local_models::download_url::DatasetClick(()), r).await.unwrap();
    item.key
}

pub(super) async fn wait_ds(ds: &Arc<HubDatasets>, key: &str, want: ItemState) -> super::items::HubItem {
    for _ in 0..1000 {
        if let Some(i) = ds.item(key).filter(|i| i.state == want) {
            return i;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("timeout: {want:?}: {:?}", ds.item(key));
}

#[tokio::test]
async fn parquet_needs_the_environment() {
    let f = fx_bare(Some(500_000)).await;
    let d = tempfile::tempdir().unwrap();
    let program = d.path().join("never");
    kagent_core::testkit::write_program(&program, "#!/bin/sh\nexit 9\n");
    let (ds, jobs) = with_fake(&f, program);
    let key = parquet_item(&ds).await;
    let waiting = wait_ds(&ds, &key, ItemState::NeedsPrepare).await;
    assert_eq!(waiting.error.as_deref(), Some(NO_ENV));
    env(&f, false);
    ds.prepare(&key).await.unwrap();
    for _ in 0..200 {
        if ds.item(&key).unwrap().error.as_deref() == Some(NO_PYARROW) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(ds.item(&key).unwrap().error.as_deref(), Some(NO_PYARROW));
    assert!(jobs.lock().unwrap().is_empty(), "nothing ran");
}

#[tokio::test]
async fn the_parquet_helper_output_is_bounded_and_cleaned() {
    let f = fx_bare(Some(500_000)).await;
    env(&f, true);
    let d = tempfile::tempdir().unwrap();
    let program = d.path().join("reader");
    let good = |n: u32| format!("{{\"i\":\"Write fn add_{n}(a: u32) -> u32 that adds {n} to its argument.\",\"s\":\"pub fn add_{n}(a: u32) -> u32 {{ a + {n} }}\"}}");
    let script = format!(
        "#!/bin/sh\nout=\"$1/out.jsonl\"\n{{ printf '{{\"i\":\"'; head -c 10485760 /dev/zero | tr '\\000' x; printf '\",\"s\":\"y\"}}\\n'; printf '%s\\n' '{}' '{}' 'not json' '{}'; }} > \"$out\"\n",
        good(1).replacen("\"s\"", "\"x\":\"extra\",\"s\"", 1),
        "{\"i\":\"Write fn two() -> u8 that returns two\\u0000\\u001b\\u202e now.\",\"s\":\"pub fn two() -> u8 { 2 }\"}",
        good(3)
    );
    kagent_core::testkit::write_program(&program, &script);
    let (ds, _) = with_fake(&f, program);
    let key = parquet_item(&ds).await;
    let done = wait_ds(&ds, &key, ItemState::Ready).await;
    let folder = PathBuf::from(&done.folder);
    let rows: Vec<Value> = std::fs::read_to_string(folder.join("rows/default__train__0000.jsonl")).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(rows.len(), 3, "the 10 MB line and the line that is not JSON are dropped: {rows:?}");
    assert!(rows.iter().all(|r| r.as_object().unwrap().keys().all(|k| k == "instruction" || k == "solution")), "extra keys are dropped");
    assert_eq!(rows[1]["instruction"], "Write fn two() -> u8 that returns two now.");
    assert_eq!((done.rows, done.dropped), (Some(3), Some(2)));
    assert!(std::fs::read_dir(f.t.t.store.root.join("work")).unwrap().next().is_none(), "the job's folder is gone");
}

#[tokio::test]
async fn a_missing_or_non_string_column_is_said() {
    let f = fx_bare(Some(500_000)).await;
    env(&f, true);
    let d = tempfile::tempdir().unwrap();
    let program = d.path().join("reader");
    let long = "z".repeat(1000);
    kagent_core::testkit::write_program(&program, format!("#!/bin/sh\necho 'the column \"instruction\" is int64, not text {long}' >&2\nexit 3\n"));
    let (ds, _) = with_fake(&f, program);
    let key = parquet_item(&ds).await;
    let failed = wait_ds(&ds, &key, ItemState::Failed).await;
    let e = failed.error.unwrap();
    assert!(e.starts_with("default/train/0000.parquet could not be read: the column \"instruction\" is int64, not text z"), "{e}");
    assert!(e.chars().count() < 400, "cut at 300 characters: {}", e.chars().count());
}

#[tokio::test]
async fn the_helper_job_has_no_network_and_only_its_file() {
    let f = fx_bare(Some(500_000)).await;
    let env_dir = env(&f, true);
    let d = tempfile::tempdir().unwrap();
    let program = d.path().join("reader");
    kagent_core::testkit::write_program(&program, "#!/bin/sh\nls \"$1\" > \"$1/../listing-$(basename \"$1\")\"\nprintf '' > \"$1/out.jsonl\"\n");
    let (ds, jobs, binds) = with_fake_binds(&f, program, Mechanism::Bwrap, Caps::default());
    let key = parquet_item(&ds).await;
    let failed = wait_ds(&ds, &key, ItemState::Failed).await;
    let job = jobs.lock().unwrap()[0].clone();
    let name = job.work.file_name().unwrap().to_string_lossy().to_string();
    let listing = std::fs::read_to_string(job.work.parent().unwrap().join(format!("listing-{name}"))).unwrap();
    assert_eq!(listing.lines().collect::<Vec<_>>(), vec!["parquet_rows.py"], "the job's folder holds only the script: the input is not linked or copied there");
    let raw = std::path::Path::new(&failed.folder).join("raw").join(super::tests_download::PARQUET);
    let ro = binds.lock().unwrap()[0].clone();
    assert_eq!(ro, vec![(std::fs::canonicalize(&raw).unwrap(), parquet::INPUT.to_string())], "the verified file is bound read-only");
    assert_eq!(std::os::unix::fs::MetadataExt::nlink(&std::fs::metadata(&raw).unwrap()), 1, "no hard link of the verified file was made");
    assert_eq!(job.argv[3], parquet::INPUT);
    assert_eq!((job.memory_mb, job.tasks_max, job.timeout.as_secs(), job.target.clone(), job.toolchain.clone()), (2048, 16, 1800, None, Some(env_dir)));
    assert_eq!(&job.argv[..2], &["/toolchain/bin/python".to_string(), "-I".into()]);
    let line = sandbox::strict_line(&job, "/home/someone", &ro);
    assert!(line.contains(&"--unshare-net".to_string()) && line.contains(&"--clearenv".to_string()));
    let binds: Vec<&String> = line.windows(2).filter(|w| w[0] == "--bind").map(|w| &w[1]).collect();
    assert_eq!(binds, vec![&job.work.display().to_string()], "the only writable place is the job's folder");
    assert_eq!(std::fs::read_to_string(job.work.join("parquet_rows.py")).ok(), None, "removed after the job");
    assert_eq!(parquet::SCRIPT.lines().map(str::trim).filter(|l| l.starts_with("import ") || l.starts_with("from ")).collect::<Vec<_>>(), vec!["import json", "import sys", "import pyarrow.parquet as pq"]);
}

#[tokio::test]
async fn a_prepared_dataset_passes_the_existing_start_and_import_checks() {
    let f = fx().await;
    f.serve(&rows_jsonl(12), &f.parquet);
    let id = f.preview().await;
    let item = f.start(req(&id, Source::Repo, &["data/train.jsonl"])).await.unwrap();
    let done = wait(&f, &item.key, ItemState::Ready).await;
    let config = crate::training::types::RunConfig {
        sources: vec!["taxonomy".into(), "dataset".into()],
        datasets: vec![crate::training::sources_config::RunDataset { id: done.dataset_id.clone().unwrap(), max: 100 }],
        ..crate::training::types::tests::test_config()
    };
    f.t.t.datasets_known(&config).unwrap();
    let lines = f.t.t.prepare_datasets(&config).unwrap();
    assert_eq!(lines.len(), 1, "one dataset, unchanged since it was added, with a known licence");
    assert_eq!((lines[0]["rows"].as_u64(), lines[0]["licence"].as_str()), (Some(12), Some("MIT")));
}

#[tokio::test]
async fn a_link_as_the_readers_output_is_not_read() {
    let f = fx_bare(Some(500_000)).await;
    env(&f, true);
    let d = tempfile::tempdir().unwrap();
    let secret = d.path().join("secret.jsonl");
    std::fs::write(&secret, line(json!({"instruction": "Write fn add_1(a: u32) -> u32 that adds 1 to its argument.", "solution": "pub fn add_1(a: u32) -> u32 { a + 1 }"}))).unwrap();
    let program = d.path().join("reader");
    kagent_core::testkit::write_program(&program, format!("#!/bin/sh\nln -s '{}' \"$1/out.jsonl\"\n", secret.display()));
    let (ds, _) = with_fake(&f, program);
    let key = parquet_item(&ds).await;
    let failed = wait_ds(&ds, &key, ItemState::Failed).await;
    assert_eq!(failed.error.as_deref(), Some("the Parquet reader's output is not a plain file: it is not read"));
    assert!(f.t.t.datasets_list().is_empty(), "nothing of the linked file became a row");
}
