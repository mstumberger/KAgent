//! The import checks a dataset again on the files as they are then (training.md section 18.4, security work): the run's own record, never
//! the registry; the SHA-256 of what is read; links and protected places; the licence rule with the setting as it is then; a row equal to a
//! held-out sample or an evaluation task is dropped. The datasets here are written by hand for the tests, not recorded from a real dataset.

use std::collections::HashSet;

use serde_json::json;

use super::sources_config::RunDataset;
use super::tests::{rig, Rig};
use super::types::tests::test_config;
use super::types::{BudgetConfig, Cell, RunConfig, Sample};

fn rows(prefix: &str, n: u32) -> String {
    (0..n).map(|i| json!({"instruction": format!("Write fn {prefix}_{i}(a: u32) -> u32 that adds {i} to its argument."), "solution": format!("pub fn {prefix}_{i}(a: u32) -> u32 {{ a + {i} }}")}).to_string() + "\n").collect()
}

fn config(id: &str) -> RunConfig {
    RunConfig { sources: vec!["taxonomy".into(), "dataset".into()], datasets: vec![RunDataset { id: id.into(), max: 100 }], budget: BudgetConfig { samples: 10, max_usd: None, max_requests: None, requests_per_minute: 600, concurrency: 1 }, ..test_config() }
}

/// A run as Start leaves it (its folder, its record of the dataset in `sources.json`), with nothing generated yet.
fn started(r: &Rig, path: &str, licence: Option<&str>) -> (String, RunConfig) {
    let ds = r.t.add_dataset(path, licence).unwrap();
    let c = config(&ds.id);
    let entries = r.t.prepare_datasets(&c).unwrap();
    let st = r.t.store.create(&c).unwrap();
    super::store::write_atomic(&r.t.store.file(&st.id, "sources.json"), &json!({"code": [], "datasets": entries}).to_string()).unwrap();
    (st.id, c)
}

/// The import of the run with the samples it already has; the state after it.
fn import(r: &Rig, id: &str, c: &RunConfig, samples: &[Sample]) -> super::types::State {
    let mut seen: HashSet<String> = samples.iter().map(|s| s.hash.clone()).collect();
    super::dataset_import::import(&r.t, id, c, samples, &mut seen);
    r.t.state(id).unwrap()
}

fn imported(r: &Rig, id: &str) -> usize {
    r.t.store.read_lines::<Sample>(id, "samples.jsonl").iter().filter(|s| s.source.starts_with("dataset:")).count()
}

fn dropped(st: &super::types::State, reason: &str) -> u32 {
    st.counts.dropped.get(reason).copied().unwrap_or(0)
}

#[test]
fn a_file_changed_after_start_imports_nothing_even_when_it_was_added_again() {
    let r = rig();
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("tasks.jsonl");
    std::fs::write(&path, rows("a", 5)).unwrap();
    let (id, c) = started(&r, path.to_str().unwrap(), Some("MIT"));
    // Replaced before the night, and added again without a licence: the registry changes, the run's record does not.
    std::fs::write(&path, rows("b", 9)).unwrap();
    r.t.settings.write().unwrap().patch(json!({"training": {"allowUnknownLicence": true}})).unwrap();
    r.t.add_dataset(path.to_str().unwrap(), None).unwrap();
    let st = import(&r, &id, &c, &[]);
    assert_eq!((st.counts.imported, imported(&r, &id), dropped(&st, "dataset: changed")), (0, 0, 1), "the rows read are not the ones checked: none is used");
    assert!(st.imported_datasets.contains(&c.datasets[0].id), "not tried again on a resume");
    assert!(!r.t.store.file(&id, &format!("import-{}.jsonl", c.datasets[0].id)).exists(), "the staging file is gone");
    assert!(r.t.store.log_tail(&id, 50).join("\n").contains("nothing imported from the dataset tasks.jsonl"));
    let again = import(&r, &id, &c, &[]);
    assert_eq!(dropped(&again, "dataset: changed"), 1, "counted once");
}

#[test]
fn an_unchanged_dataset_is_imported_from_the_runs_record() {
    let r = rig();
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("tasks.jsonl");
    std::fs::write(&path, rows("a", 5)).unwrap();
    let (id, c) = started(&r, path.to_str().unwrap(), Some("MIT"));
    r.t.remove_dataset(&c.datasets[0].id).unwrap();
    let st = import(&r, &id, &c, &[]);
    assert_eq!((st.counts.imported, imported(&r, &id)), (5, 5), "the registry entry is gone, the run's record is enough");
}

#[test]
fn the_licence_rule_runs_again_with_the_setting_as_it_is_then() {
    let r = rig();
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.jsonl"), rows("a", 4)).unwrap();
    std::fs::write(d.path().join("LICENSE"), "MIT License\n\nPermission is hereby granted, free of charge, to any person\nobtaining a copy of this software\n").unwrap();
    let (id, c) = started(&r, d.path().to_str().unwrap(), None);
    std::fs::remove_file(d.path().join("LICENSE")).unwrap();
    let st = import(&r, &id, &c, &[]);
    assert_eq!((st.counts.imported, dropped(&st, "dataset: licence")), (0, 1), "the licence file is gone and datasets without one are not allowed");
    // The owner's own statement of the licence holds.
    let e = tempfile::tempdir().unwrap();
    std::fs::write(e.path().join("b.jsonl"), rows("b", 3)).unwrap();
    let (id2, c2) = started(&r, e.path().to_str().unwrap(), Some("CC0-1.0"));
    assert_eq!(import(&r, &id2, &c2, &[]).counts.imported, 3);
}

#[test]
fn a_file_turned_into_a_link_is_not_followed() {
    let r = rig();
    let d = tempfile::tempdir().unwrap();
    let text = rows("a", 4);
    std::fs::write(d.path().join("a.jsonl"), &text).unwrap();
    let (id, c) = started(&r, d.path().to_str().unwrap(), Some("MIT"));
    let far = tempfile::tempdir().unwrap();
    std::fs::write(far.path().join("same.jsonl"), &text).unwrap();
    std::fs::remove_file(d.path().join("a.jsonl")).unwrap();
    std::os::unix::fs::symlink(far.path().join("same.jsonl"), d.path().join("a.jsonl")).unwrap();
    let st = import(&r, &id, &c, &[]);
    assert_eq!((st.counts.imported, dropped(&st, "dataset: link")), (0, 1), "the same bytes behind a link are still not read");
}

#[test]
fn a_row_equal_to_a_held_out_sample_or_an_evaluation_task_is_dropped() {
    let r = rig();
    let d = tempfile::tempdir().unwrap();
    let task = super::eval::general().into_iter().next().unwrap();
    let held = Sample { id: "s00007".into(), cell: Cell { index: 7, concept: "c".into(), task_type: "implement".into(), difficulty: "easy".into(), domain: "d".into(), heldout: true }, instruction: "Write fn mul(a: u32, b: u32) -> u32 that multiplies.".into(), solution: "pub fn mul(a: u32, b: u32) -> u32 { a * b }".into(), explanation: String::new(), tests: String::new(), hash: "h".into(), source: String::new() };
    let mut text = rows("a", 2);
    text.push_str(&format!("{}\n", json!({"instruction": task.instruction.to_uppercase(), "solution": "pub fn other() -> u32 { 1 }"})));
    text.push_str(&format!("{}\n", json!({"instruction": "Write a product function for two unsigned numbers, please.", "solution": format!("  {}  ", held.solution)})));
    std::fs::write(d.path().join("t.jsonl"), text).unwrap();
    let (id, c) = started(&r, d.path().join("t.jsonl").to_str().unwrap(), Some("MIT"));
    let st = import(&r, &id, &c, std::slice::from_ref(&held));
    assert_eq!((st.counts.imported, dropped(&st, "dataset: held-out")), (2, 2), "the evaluation task (any case) and the held-out solution (any spacing) are not trained on");
}

#[test]
fn nothing_below_reaches_the_samples_before_every_hash_matched() {
    let r = rig();
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.jsonl"), rows("a", 3)).unwrap();
    std::fs::write(d.path().join("b.jsonl"), rows("b", 3)).unwrap();
    let (id, c) = started(&r, d.path().to_str().unwrap(), Some("MIT"));
    // The first file is unchanged, the second changed: not even the first file's rows are kept.
    std::fs::write(d.path().join("b.jsonl"), rows("c", 3)).unwrap();
    let st = import(&r, &id, &c, &[]);
    assert_eq!((st.counts.imported, imported(&r, &id), dropped(&st, "dataset: changed")), (0, 0, 1));
    assert_eq!(std::fs::metadata(r.t.store.file(&id, "samples.jsonl")).map(|m| m.len()).unwrap_or(0), 0);
}
