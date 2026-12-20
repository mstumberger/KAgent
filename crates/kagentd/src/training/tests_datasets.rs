//! Datasets on disk (training.md section 18.4): each refusal of a path, the licence from the owner, a file or the card, the checks of
//! Start, and the import: rows become train samples, are never held out, do not count toward the teacher's target, and a resumed run
//! imports nothing twice. The datasets here are written by hand for the tests, not recorded from a real dataset.

use std::path::Path;

use serde_json::json;

use super::datasets::{inspect, licences};
use super::sources_config::RunDataset;
use super::tests::{local_teacher, rig_with, Rig, Scripted};
use super::tests_generate::answer;
use super::types::tests::test_config;
use super::types::{BudgetConfig, Outcome, RunConfig, Sample, Stage, Verdict};
use crate::local_models::pull::Refusal;

fn rows(n: u32) -> String {
    (0..n).map(|i| json!({"instruction": format!("Write fn add_{i}(a: u32) -> u32 that adds {i} to its argument."), "solution": format!("pub fn add_{i}(a: u32) -> u32 {{ a + {i} }}"), "explanation": "Plain addition."}).to_string() + "\n").collect()
}

fn dataset(dir: &Path, name: &str, n: u32) -> String {
    let p = dir.join(name);
    std::fs::write(&p, rows(n)).unwrap();
    p.display().to_string()
}

fn variation(req: &kagent_core::model::ModelRequest) -> u32 {
    let text = req.messages.first().map(|m| m.content.clone()).unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("Variation: ")).and_then(|n| n.trim().parse().ok()).unwrap_or(0)
}

fn rig() -> Rig {
    let r = rig_with(Scripted::new(|_, req| Ok(answer(variation(req), None))), local_teacher());
    *r.t.stop_after.lock().unwrap() = Some(Stage::Generating);
    r
}

fn with_dataset(id: &str, max: u32, samples: u32) -> RunConfig {
    RunConfig { sources: vec!["taxonomy".into(), "dataset".into()], datasets: vec![RunDataset { id: id.into(), max }], budget: BudgetConfig { samples, max_usd: None, max_requests: None, requests_per_minute: 600, concurrency: 1 }, ..test_config() }
}

/// A run whose reading of its sources fails at Start: it is made, then it ends `failed` with the refusal, and nothing more runs.
async fn failed(r: &Rig, config: RunConfig) -> String {
    let s = r.t.start(config).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&s.id).unwrap();
    assert_eq!((st.state, st.stage), (super::types::RunState::Failed, None));
    st.error.unwrap()
}

fn invalid(e: Refusal) -> String {
    match e {
        Refusal::Invalid(m) => m,
        other => panic!("not a 400: {other:?}"),
    }
}

#[test]
fn each_refusal_of_a_path_has_the_words_of_the_spec() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(inspect("data/x.jsonl", None).unwrap_err(), "the dataset data/x.jsonl is not an absolute path");
    assert_eq!(inspect("/root/x.jsonl", None).unwrap_err(), "the dataset /root/x.jsonl is a protected place (KAgent's own data, credentials, keys): it is never a source");
    let link = d.path().join("innocent");
    std::os::unix::fs::symlink("/root", &link).unwrap();
    assert!(inspect(link.to_str().unwrap(), None).unwrap_err().contains("is a protected place"), "the canonical path decides too");
    let home = std::env::var("HOME").unwrap();
    assert_eq!(inspect(&home, None).unwrap_err(), format!("the dataset {home} is a protected place (KAgent's own data, credentials, keys): it is never a source"), "a folder that holds a protected place");
    let missing = d.path().join("nope.jsonl");
    assert_eq!(inspect(missing.to_str().unwrap(), None).unwrap_err(), format!("the dataset {} does not exist", missing.display()));
    std::fs::write(d.path().join("t.csv"), "a,b\n").unwrap();
    assert_eq!(inspect(d.path().join("t.csv").to_str().unwrap(), None).unwrap_err(), "only .jsonl and .json files are read (one JSON object per line, or an array of objects); t.csv is not one");
    let empty = d.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::write(empty.join("notes.txt"), "x").unwrap();
    assert_eq!(inspect(empty.to_str().unwrap(), None).unwrap_err(), "no .jsonl or .json file is in empty");
    let outside = tempfile::tempdir().unwrap();
    let leaky = d.path().join("leaky");
    std::fs::create_dir_all(leaky.join("sub")).unwrap();
    dataset(&leaky, "a.jsonl", 2);
    std::os::unix::fs::symlink(outside.path().join("far.jsonl"), leaky.join("sub/far.jsonl")).unwrap();
    assert_eq!(inspect(leaky.to_str().unwrap(), None).unwrap_err(), format!("the dataset {} holds a link that leads outside it: it is not read", leaky.display()));
    std::fs::write(d.path().join("bad.jsonl"), "{\"text\": \"no fields\"}\n").unwrap();
    assert_eq!(inspect(d.path().join("bad.jsonl").to_str().unwrap(), None).unwrap_err(), "no row of bad.jsonl has an instruction and a solution (fields read: instruction, prompt, question, problem; solution, output, response, completion, answer, code)");
    let good = dataset(d.path(), "good.jsonl", 3);
    assert_eq!(inspect(&good, Some("WTFPL-9")).unwrap_err(), "\"WTFPL-9\" is not a licence KAgent knows (an SPDX id of the list, for example MIT or Apache-2.0)");
}

#[test]
fn the_licence_comes_from_the_owner_a_licence_file_or_the_card() {
    assert!(licences().len() >= 15 && licences().iter().any(|l| l.id == "Apache-2.0"), "the shipped list parses");
    let d = tempfile::tempdir().unwrap();
    let path = dataset(d.path(), "tasks.jsonl", 4);
    let plain = inspect(&path, None).unwrap();
    assert_eq!((plain.licence.as_deref(), plain.licence_from.as_deref(), plain.rows), (None, None, 4));
    assert!(plain.id.starts_with("ds-") && plain.id.len() == 11 && plain.files.iter().map(|f| f.rel.as_str()).collect::<Vec<_>>() == ["tasks.jsonl"]);
    let owner = inspect(&path, Some("mit")).unwrap();
    assert_eq!((owner.licence.as_deref(), owner.licence_from.as_deref()), (Some("MIT"), Some("owner")));
    // A lone file in a shared folder takes neither the folder's licence file nor its card.
    std::fs::write(d.path().join("README.md"), "---\nlanguage:\n- en\nlicense: apache-2.0\n---\n# Tasks\n").unwrap();
    std::fs::write(d.path().join("LICENSE"), MIT).unwrap();
    std::fs::write(d.path().join("LICENSE-node.txt"), MIT).unwrap();
    assert_eq!(inspect(&path, None).unwrap().licence, None, "the folder's LICENSE is not the file's");
    std::fs::write(d.path().join("tasks.jsonl.LICENSE"), MIT).unwrap();
    let own = inspect(&path, None).unwrap();
    assert_eq!((own.licence.as_deref(), own.licence_from.as_deref()), (Some("MIT"), Some("file:tasks.jsonl.LICENSE")), "a sibling named for the file");
    // A folder: its LICENSE before its card (a card's front matter written by hand after the plan, not from documentation and not recorded).
    let f = tempfile::tempdir().unwrap();
    dataset(f.path(), "a.jsonl", 2);
    std::fs::write(f.path().join("README.md"), "---\nlanguage:\n- en\nlicense: apache-2.0\n---\n# Tasks\n").unwrap();
    let folder = f.path().to_str().unwrap();
    let card = inspect(folder, None).unwrap();
    assert_eq!((card.licence.as_deref(), card.licence_from.as_deref()), (Some("Apache-2.0"), Some("card")));
    std::fs::write(f.path().join("LICENSE-THIRD-PARTY"), MIT).unwrap();
    assert_eq!(inspect(folder, None).unwrap().licence_from.as_deref(), Some("card"), "only exact names are licence files");
    std::fs::write(f.path().join("LICENSE"), MIT).unwrap();
    let file = inspect(folder, None).unwrap();
    assert_eq!((file.licence.as_deref(), file.licence_from.as_deref()), (Some("MIT"), Some("file:LICENSE")), "a licence file is read before the card");
    std::fs::write(f.path().join("LICENSE"), "GNU LESSER GENERAL PUBLIC LICENSE\n  Version 3, 29 June 2007\n").unwrap();
    assert_eq!(inspect(folder, None).unwrap().licence.as_deref(), Some("LGPL-3.0"), "the lesser licence before the general one");
    std::fs::write(f.path().join("COPYING.txt"), MIT).unwrap();
    assert_eq!(inspect(folder, None).unwrap().licence_from.as_deref(), Some("card"), "two files naming two licences answer nothing");
}

const MIT: &str = "MIT License\n\nPermission is hereby granted, free of charge, to any person\nobtaining a copy of this software\n";

#[test]
fn a_folder_is_read_two_levels_deep_and_added_removed_and_replaced_in_the_registry() {
    let r = rig();
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("a/b/c")).unwrap();
    dataset(d.path(), "top.jsonl", 2);
    dataset(&d.path().join("a"), "one.json.jsonl", 1);
    std::fs::write(d.path().join("a/arr.json"), format!("[{}]", rows(1).trim())).unwrap();
    dataset(&d.path().join("a/b/c"), "deep.jsonl", 5);
    let added = r.t.add_dataset(d.path().to_str().unwrap(), None).unwrap();
    assert_eq!(added.files.iter().map(|f| f.rel.as_str()).collect::<Vec<_>>(), ["a/arr.json", "a/one.json.jsonl", "top.jsonl"], "the third level is not read");
    assert_eq!(added.rows, 4);
    assert_eq!(r.t.datasets_list().len(), 1);
    let again = r.t.add_dataset(d.path().to_str().unwrap(), Some("CC0-1.0")).unwrap();
    assert_eq!((r.t.datasets_list().len(), again.id == added.id), (1, true), "the same path replaces its entry");
    assert_eq!(r.t.datasets_list()[0].licence.as_deref(), Some("CC0-1.0"));
    r.t.remove_dataset(&added.id).unwrap();
    assert!(r.t.datasets_list().is_empty() && d.path().join("top.jsonl").exists(), "only the entry goes, the files stay");
    assert!(matches!(r.t.remove_dataset(&added.id), Err(Refusal::Missing(_))));
}

#[tokio::test]
async fn start_refuses_an_unknown_a_changed_and_an_unlicensed_dataset_unless_allowed() {
    let r = rig();
    let d = tempfile::tempdir().unwrap();
    assert_eq!(invalid(r.t.start(with_dataset("ds-0000abcd", 5, 10)).unwrap_err()), "no dataset ds-0000abcd: add it first");
    let path = dataset(d.path(), "tasks.jsonl", 6);
    let ds = r.t.add_dataset(&path, None).unwrap();
    assert_eq!(failed(&r, with_dataset(&ds.id, 5, 10)).await, "the dataset tasks.jsonl has no known licence: KAgent does not use it unless you allow datasets without a known licence (Settings, Training)");
    r.t.settings.write().unwrap().patch(json!({"training": {"allowUnknownLicence": true}})).unwrap();
    std::fs::write(&path, rows(7)).unwrap();
    assert_eq!(failed(&r, with_dataset(&ds.id, 5, 10)).await, "the dataset tasks.jsonl changed since it was added (its SHA-256 differs): add it again so its licence and rows are read anew");
    let renewed = r.t.add_dataset(&path, None).unwrap();
    assert!(renewed.id != ds.id && r.t.datasets_list().len() == 1, "a changed dataset added again is a new record, and the old one is gone");
    assert_eq!(invalid(r.t.start(with_dataset(&ds.id, 5, 10)).unwrap_err()), format!("no dataset {}: add it first", ds.id));
    let s = r.t.start(with_dataset(&renewed.id, 5, 10)).unwrap();
    r.t.wait_idle().await;
    let sources: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(r.t.store.file(&s.id, "sources.json")).unwrap()).unwrap();
    assert_eq!((sources["datasets"][0]["rows"].as_u64(), sources["datasets"][0]["licence"].is_null()), (Some(7), true));
}

#[tokio::test]
async fn imported_rows_are_train_samples_not_counted_toward_the_target_and_a_resume_imports_nothing_twice() {
    let r = rig();
    let d = tempfile::tempdir().unwrap();
    let mut text = rows(8);
    text.push_str("{\"instruction\": \"too short\", \"solution\": \"x\"}\n");
    text.push_str(&format!("{}\n", json!({"instruction": "Write fn add_0(a: u32) -> u32 that adds 0 to its argument.", "solution": "pub fn add_0(a: u32) -> u32 { a }"})));
    std::fs::write(d.path().join("tasks.jsonl"), text).unwrap();
    let ds = r.t.add_dataset(d.path().join("tasks.jsonl").to_str().unwrap(), Some("MIT")).unwrap();
    let mut c = with_dataset(&ds.id, 9, 10);
    c.budget.max_requests = Some(3);
    let s = r.t.start(c).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&s.id).unwrap();
    assert_eq!(st.pause.as_ref().unwrap().kind, "budget-requests");
    assert_eq!((st.counts.imported, st.counts.generated, r.teacher.count()), (8, 3, 3), "eight rows in, the teacher's three are its own count");
    assert_eq!((st.counts.dropped.get("dataset: schema"), st.counts.dropped.get("dataset: duplicate")), (Some(&1), Some(&1)));
    let samples: Vec<Sample> = r.t.store.read_lines(&s.id, "samples.jsonl");
    let imported: Vec<&Sample> = samples.iter().filter(|x| x.source == format!("dataset:{}", ds.id)).collect();
    assert_eq!(imported.len(), 8);
    assert!(imported.iter().all(|x| !x.cell.heldout && x.id.starts_with('d') && x.id.len() == 6));
    // A resume after a stop before the record was written (the counts come after it, so they were not made either): the rows with an id
    // already in samples.jsonl are skipped, and the dataset is counted once.
    r.t.update(&s.id, |st| {
        st.imported_datasets.clear();
        st.counts.imported -= 8;
        st.counts.train -= 8;
        st.counts.dropped.retain(|k, _| !k.starts_with("dataset:"));
    });
    let mut b = with_dataset(&ds.id, 9, 10).budget;
    b.max_requests = Some(100);
    r.t.resume(&s.id, Some(b)).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&s.id).unwrap();
    let samples: Vec<Sample> = r.t.store.read_lines(&s.id, "samples.jsonl");
    assert_eq!(samples.iter().filter(|x| x.source.starts_with("dataset:")).count(), 8, "nothing imported twice");
    assert_eq!((st.counts.imported, st.counts.generated), (8, 10), "the teacher went on to its own target of ten");
    assert_eq!((st.counts.dropped.get("dataset: schema"), st.counts.dropped.get("dataset: duplicate")), (Some(&1), Some(&1)), "a row already imported is skipped by its id, not dropped as a duplicate of itself");
    let ids: std::collections::HashSet<&String> = samples.iter().map(|x| &x.id).collect();
    assert_eq!(ids.len(), samples.len());
    // Validation reads every sample; accepted rows go to train.jsonl and never to heldout.jsonl.
    let verdicts: Vec<Verdict> = samples.iter().map(|x| Verdict { id: x.id.clone(), outcome: Outcome::Accepted, reason: String::new() }).collect();
    super::validate::build_sets(&r.t.store, &s.id, &samples, &verdicts).unwrap();
    let train = std::fs::read_to_string(r.t.store.file(&s.id, "train.jsonl")).unwrap();
    let held = std::fs::read_to_string(r.t.store.file(&s.id, "heldout.jsonl")).unwrap();
    assert!(imported.iter().all(|x| train.contains(&format!("\"id\":\"{}\"", x.id)) && !held.contains(&format!("\"id\":\"{}\"", x.id))));
}
