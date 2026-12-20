//! The rows of a dataset on disk (training.md section 18.4): read with bounds, the fields found under their usual names, the bounds of a
//! teacher's sample, a secret in any field dropped; and the import of a run's datasets as samples before the teacher's cells. A row is
//! data: its text is never read as an instruction to KAgent.

use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::taxonomy::instruction_hash;
use super::types::{Cell, RunConfig, Sample};
use super::Training;

pub const MAX_LINES: usize = 200_000;
pub const MAX_LINE: usize = 256 * 1024;
/// A `.json` file is read whole: above this it is refused (`.jsonl` is read a line at a time).
pub const MAX_JSON_FILE: u64 = 128 * 1024 * 1024;
const INSTRUCTION: [&str; 4] = ["instruction", "prompt", "question", "problem"];
const SOLUTION: [&str; 6] = ["solution", "output", "response", "completion", "answer", "code"];

/// A usable row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub instruction: String,
    pub solution: String,
    pub explanation: String,
    pub tests: String,
}

/// Why a row is not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowDrop {
    Schema,
    Secret,
}

fn first(v: &Value, names: &[&str]) -> String {
    names.iter().find_map(|n| v.get(*n).and_then(Value::as_str).filter(|s| !s.trim().is_empty())).unwrap_or("").trim().to_string()
}

/// Code given in a fence becomes the code of the fence; code that still holds one, or a fence without a function, is no code.
fn plain_code(text: String) -> Option<String> {
    if !text.contains("```") {
        return Some(text);
    }
    super::eval::extract_code(&text).map(|c| c.trim().to_string()).filter(|c| !c.contains("```"))
}

/// A row of a dataset as a sample's fields, checked against the bounds of a teacher's sample.
pub fn row_of(v: &Value) -> Result<Row, RowDrop> {
    if !v.is_object() {
        return Err(RowDrop::Schema);
    }
    let instruction = first(v, &INSTRUCTION);
    let solution = plain_code(first(v, &SOLUTION)).ok_or(RowDrop::Schema)?;
    let tests = plain_code(first(v, &["tests", "test"])).ok_or(RowDrop::Schema)?;
    let explanation = first(v, &["explanation", "rationale"]);
    let n = |s: &str| s.chars().count();
    if !(20..=8_000).contains(&n(&instruction)) || !(10..=24_000).contains(&n(&solution)) || n(&explanation) > 6_000 || n(&tests) > 24_000 {
        return Err(RowDrop::Schema);
    }
    let row = Row { instruction, solution, explanation, tests };
    if [&row.instruction, &row.solution, &row.explanation, &row.tests].iter().any(|f| kagent_core::secrets::find_secret(f).is_some()) {
        return Err(RowDrop::Secret);
    }
    Ok(row)
}

/// One line into `buf`: `(done, fits)`. `done` at the end of the file; a line longer than `MAX_LINE` is read to its end and does not fit.
fn bounded_line(reader: &mut impl BufRead, buf: &mut Vec<u8>) -> std::io::Result<(bool, bool)> {
    buf.clear();
    let n = reader.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', buf)?;
    if n == 0 {
        return Ok((true, false));
    }
    if buf.len() > MAX_LINE && buf.last() != Some(&b'\n') {
        let mut rest = Vec::new();
        loop {
            rest.clear();
            let m = reader.by_ref().take(MAX_LINE as u64).read_until(b'\n', &mut rest)?;
            if m == 0 || rest.last() == Some(&b'\n') {
                break;
            }
        }
        return Ok((false, false));
    }
    Ok((false, true))
}

/// Every row of a `.jsonl` or `.json` file in order, to `f`; `f` answers false to stop.
pub fn each_row(path: &Path, mut f: impl FnMut(Result<Row, RowDrop>) -> bool) -> std::io::Result<()> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) {
        let mut text = String::new();
        std::fs::File::open(path)?.take(MAX_JSON_FILE + 1).read_to_string(&mut text)?;
        let rows = match serde_json::from_str::<Value>(&text) {
            Ok(Value::Array(items)) => items,
            _ => {
                f(Err(RowDrop::Schema));
                return Ok(());
            }
        };
        for v in rows.iter().take(MAX_LINES) {
            if !f(row_of(v)) {
                break;
            }
        }
        return Ok(());
    }
    let mut reader = BufReader::new(std::fs::File::open(path)?);
    let mut buf = Vec::new();
    for _ in 0..MAX_LINES {
        let (done, fits) = bounded_line(&mut reader, &mut buf)?;
        if done {
            break;
        }
        if fits && String::from_utf8_lossy(&buf).trim().is_empty() {
            continue;
        }
        let row = if fits { serde_json::from_slice::<Value>(&buf).map_err(|_| RowDrop::Schema).and_then(|v| row_of(&v)) } else { Err(RowDrop::Schema) };
        if !f(row) {
            break;
        }
    }
    Ok(())
}

/// A line of `imports.jsonl`: a dataset whose import is complete.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Imported {
    dataset: String,
    kept: u32,
}

/// Before the teacher's cells: each dataset of the run gives its first `max` usable rows as samples (`d<5 digits>`, never held out, not
/// counted toward the teacher's target). A resumed run skips a row whose id is in `samples.jsonl`, and a dataset whose import is complete.
pub(super) fn import(hub: &Training, id: &str, config: &RunConfig, samples: &[Sample], seen: &mut HashSet<String>) {
    let existing: HashSet<&str> = samples.iter().map(|s| s.id.as_str()).collect();
    let done: Vec<Imported> = hub.store.read_lines(id, "imports.jsonl");
    let registry = hub.datasets_list();
    for (i, rd) in config.datasets.iter().enumerate() {
        if done.iter().any(|d| d.dataset == rd.id) {
            continue;
        }
        let Some(ds) = registry.iter().find(|d| d.id == rd.id) else {
            hub.store.log(id, &format!("the dataset {} is no longer in the registry: nothing imported from it", rd.id));
            continue;
        };
        let base = i as u32 * super::sources_config::MAX_ROWS;
        let (mut kept, mut added) = (0u32, 0u32);
        let mut drops: BTreeMap<String, u32> = BTreeMap::new();
        let source = format!("dataset:{}", ds.id);
        for file in ds.files.iter() {
            let path = ds.root().join(file);
            let read = each_row(&path, |row| {
                if kept >= rd.max {
                    return false;
                }
                let r = match row {
                    Ok(r) => r,
                    Err(d) => {
                        *drops.entry(if d == RowDrop::Secret { "dataset: secret" } else { "dataset: schema" }.into()).or_default() += 1;
                        return true;
                    }
                };
                let sid = format!("d{:05}", base + kept);
                if existing.contains(sid.as_str()) {
                    kept += 1;
                    return true;
                }
                let hash = instruction_hash(&r.instruction);
                if !seen.insert(hash.clone()) {
                    *drops.entry("dataset: duplicate".into()).or_default() += 1;
                    return true;
                }
                let cell = Cell { index: base + kept, concept: "dataset".into(), task_type: "implement".into(), difficulty: String::new(), domain: String::new(), heldout: false };
                let sample = Sample { id: sid, cell, instruction: r.instruction, solution: r.solution, explanation: r.explanation, tests: r.tests, hash, source: source.clone() };
                if hub.store.append(id, "samples.jsonl", &sample).is_ok() {
                    kept += 1;
                    added += 1;
                }
                true
            });
            if let Err(e) = read {
                hub.store.log(id, &format!("the dataset {} could not be read: {e}", ds.name));
            }
            if kept >= rd.max {
                break;
            }
        }
        // The record first, then the counts: a run that stopped before the record counted nothing of this dataset, so the read that
        // follows counts all of it (the rows kept before, skipped by their id, included) and nothing is counted twice.
        let _ = hub.store.append(id, "imports.jsonl", &Imported { dataset: rd.id.clone(), kept });
        hub.update(id, |s| {
            s.counts.imported += kept;
            s.counts.train += kept;
            for (k, n) in &drops {
                *s.counts.dropped.entry(k.clone()).or_default() += n;
            }
        });
        hub.store.log(id, &format!("imported {kept} rows of the dataset {} ({added} read now)", ds.name));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_row_is_read_from_its_usual_fields_and_a_fence_gives_its_code() {
        let r = row_of(&json!({"prompt": "Write fn twice(x: u32) -> u32 that doubles x.", "response": "```rust\npub fn twice(x: u32) -> u32 { x * 2 }\n```", "rationale": "Doubling."})).unwrap();
        assert_eq!(r.solution, "pub fn twice(x: u32) -> u32 { x * 2 }");
        assert_eq!(r.explanation, "Doubling.");
        assert!(r.tests.is_empty());
        let r = row_of(&json!({"instruction": "", "question": "Write fn one() -> u8 returning the number one.", "code": "pub fn one() -> u8 { 1 }", "test": "#[test] fn t() { assert_eq!(super::one(), 1); }"})).unwrap();
        assert!(r.instruction.starts_with("Write fn one") && r.tests.starts_with("#[test]"));
    }

    #[test]
    fn a_row_outside_the_bounds_or_with_a_secret_is_dropped() {
        assert_eq!(row_of(&json!({"instruction": "short", "solution": "pub fn a() {}"})), Err(RowDrop::Schema));
        assert_eq!(row_of(&json!({"instruction": "Write a function that does a thing well.", "solution": "x"})), Err(RowDrop::Schema));
        assert_eq!(row_of(&json!({"instruction": "Write a function that does a thing well."})), Err(RowDrop::Schema));
        assert_eq!(row_of(&json!(["not", "an", "object"])), Err(RowDrop::Schema));
        assert_eq!(row_of(&json!({"instruction": "x".repeat(8_001), "solution": "pub fn a() {}"})), Err(RowDrop::Schema));
        let key = format!("ghp_{}", "m4n5b6v7".repeat(3));
        assert_eq!(row_of(&json!({"instruction": "Write a function that returns the token.", "solution": format!("pub fn k() -> &'static str {{ \"{key}\" }}")})), Err(RowDrop::Secret));
    }

    #[test]
    fn lines_are_bounded_counted_and_a_json_file_is_an_array() {
        let d = tempfile::tempdir().unwrap();
        let good = json!({"instruction": "Write fn zero() -> u8 that returns zero.", "solution": "pub fn zero() -> u8 { 0 }"}).to_string();
        let long = format!("{{\"instruction\": \"{}\"}}", "y".repeat(MAX_LINE + 10));
        std::fs::write(d.path().join("a.jsonl"), format!("{good}\n\nnot json\n{long}\n{good}\n")).unwrap();
        let mut got = Vec::new();
        each_row(&d.path().join("a.jsonl"), |r| {
            got.push(r.is_ok());
            true
        })
        .unwrap();
        assert_eq!(got, vec![true, false, false, true], "the empty line is skipped, the broken and the long one are schema drops");
        std::fs::write(d.path().join("b.json"), format!("[{good}, {{\"x\": 1}}]")).unwrap();
        let mut n = 0;
        each_row(&d.path().join("b.json"), |r| {
            n += usize::from(r.is_ok());
            true
        })
        .unwrap();
        assert_eq!(n, 1);
        std::fs::write(d.path().join("c.json"), good).unwrap();
        let mut seen = Vec::new();
        each_row(&d.path().join("c.json"), |r| {
            seen.push(r.is_ok());
            true
        })
        .unwrap();
        assert_eq!(seen, vec![false], "a .json file is an array of objects");
    }
}
